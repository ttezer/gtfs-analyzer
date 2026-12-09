use crate::{DeflateErrorKind, Error, Result};
use std::sync::Arc;

const WINDOW_SIZE: usize = 32 * 1024;
const WINDOW_MASK: usize = WINDOW_SIZE - 1;
const HUFFMAN_ROOT_BITS: u8 = 10;
const HUFFMAN_ROOT_SIZE: usize = 1 << HUFFMAN_ROOT_BITS;
const HUFFMAN_ROOT_MASK: u64 = HUFFMAN_ROOT_SIZE as u64 - 1;
/// Output slack the fast loop keeps free: the longest match plus the 16-byte copy overrun.
const FAST_OUTPUT_SLACK: usize = 258 + 16;
const CODE_LENGTH_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];
const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DISTANCE_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DISTANCE_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeflateStatus {
    NeedInput,
    NeedOutput,
    BlockBoundary,
    Done,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessResult {
    pub input_consumed: usize,
    pub output_written: usize,
    pub status: DeflateStatus,
    pub bit_position: u64,
}

pub struct DeflateDecoder {
    bits: BitReader,
    phase: Phase,
    window: [u8; WINDOW_SIZE],
    window_pos: usize,
    output_total: u64,
    fixed_trees: Option<(Arc<Huffman>, Arc<Huffman>)>,
}

impl DeflateDecoder {
    pub fn new() -> Self {
        Self {
            bits: BitReader::new(),
            phase: Phase::BlockHeader,
            window: [0; WINDOW_SIZE],
            window_pos: 0,
            output_total: 0,
            fixed_trees: None,
        }
    }

    pub fn process(
        &mut self,
        input: &[u8],
        output: &mut [u8],
        input_is_final: bool,
    ) -> Result<ProcessResult> {
        let mut input_pos = 0usize;
        let mut output_pos = 0usize;

        loop {
            let phase = std::mem::replace(&mut self.phase, Phase::Failed);
            match phase {
                Phase::Done => {
                    self.phase = Phase::Done;
                    return self.result(input_pos, &output[..output_pos], DeflateStatus::Done);
                }
                Phase::Failed => {
                    return Err(Error::InvalidDeflate(DeflateErrorKind::InvalidHuffmanCode));
                }
                Phase::BlockHeader => {
                    let header = match self.bits.read_bits(input, &mut input_pos, 3) {
                        Some(value) => value,
                        None => {
                            return self.need_input(
                                Phase::BlockHeader,
                                input_is_final,
                                input_pos,
                                &output[..output_pos],
                            )
                        }
                    };
                    let final_block = header & 1 != 0;
                    match (header >> 1) & 3 {
                        0 => {
                            self.bits.align_to_byte();
                            self.phase = Phase::StoredHeader { final_block };
                        }
                        1 => {
                            if self.fixed_trees.is_none() {
                                let (literal, distance) = fixed_trees()?;
                                self.fixed_trees = Some((Arc::new(literal), Arc::new(distance)));
                            }
                            let (literal, distance) = self
                                .fixed_trees
                                .as_ref()
                                .expect("fixed Huffman trees were initialized")
                                .clone();
                            self.phase = Phase::Compressed(CompressedState::new(
                                literal,
                                Some(distance),
                                final_block,
                            ));
                        }
                        2 => self.phase = Phase::Dynamic(DynamicState::new(final_block)),
                        _ => return self.fail(DeflateErrorKind::ReservedBlockType),
                    }
                }
                Phase::StoredHeader { final_block } => {
                    self.bits.align_to_byte();
                    let header = match self.bits.read_bits(input, &mut input_pos, 32) {
                        Some(value) => value,
                        None => {
                            return self.need_input(
                                Phase::StoredHeader { final_block },
                                input_is_final,
                                input_pos,
                                &output[..output_pos],
                            )
                        }
                    };
                    let length = header as u16;
                    let complement = (header >> 16) as u16;
                    if length != !complement {
                        return self.fail(DeflateErrorKind::StoredLengthComplementMismatch);
                    }
                    self.phase = Phase::StoredData {
                        final_block,
                        remaining: length,
                    };
                }
                Phase::StoredData {
                    final_block,
                    mut remaining,
                } => {
                    while remaining > 0 {
                        if output_pos == output.len() {
                            self.phase = Phase::StoredData {
                                final_block,
                                remaining,
                            };
                            return self.result(
                                input_pos,
                                &output[..output_pos],
                                DeflateStatus::NeedOutput,
                            );
                        }
                        let byte = match self.bits.read_bits(input, &mut input_pos, 8) {
                            Some(value) => value as u8,
                            None => {
                                return self.need_input(
                                    Phase::StoredData {
                                        final_block,
                                        remaining,
                                    },
                                    input_is_final,
                                    input_pos,
                                    &output[..output_pos],
                                )
                            }
                        };
                        self.emit(byte, output, &mut output_pos)?;
                        remaining -= 1;
                    }
                    if final_block {
                        self.phase = Phase::Done;
                        return self.result(input_pos, &output[..output_pos], DeflateStatus::Done);
                    }
                    self.phase = Phase::BlockHeader;
                    return self.result(
                        input_pos,
                        &output[..output_pos],
                        DeflateStatus::BlockBoundary,
                    );
                }
                Phase::Dynamic(mut dynamic) => {
                    match self.advance_dynamic(&mut dynamic, input, &mut input_pos)? {
                        DynamicProgress::NeedInput => {
                            return self.need_input(
                                Phase::Dynamic(dynamic),
                                input_is_final,
                                input_pos,
                                &output[..output_pos],
                            )
                        }
                        DynamicProgress::Ready(literal, distance, final_block) => {
                            self.phase = Phase::Compressed(CompressedState::new(
                                Arc::new(literal),
                                distance.map(Arc::new),
                                final_block,
                            ));
                        }
                    }
                }
                Phase::Compressed(mut compressed) => {
                    match self.advance_compressed(
                        &mut compressed,
                        input,
                        &mut input_pos,
                        output,
                        &mut output_pos,
                    )? {
                        CompressedProgress::NeedInput => {
                            return self.need_input(
                                Phase::Compressed(compressed),
                                input_is_final,
                                input_pos,
                                &output[..output_pos],
                            )
                        }
                        CompressedProgress::NeedOutput => {
                            self.phase = Phase::Compressed(compressed);
                            return self.result(
                                input_pos,
                                &output[..output_pos],
                                DeflateStatus::NeedOutput,
                            );
                        }
                        CompressedProgress::BlockBoundary => {
                            self.phase = Phase::BlockHeader;
                            return self.result(
                                input_pos,
                                &output[..output_pos],
                                DeflateStatus::BlockBoundary,
                            );
                        }
                        CompressedProgress::Done => {
                            self.phase = Phase::Done;
                            return self.result(
                                input_pos,
                                &output[..output_pos],
                                DeflateStatus::Done,
                            );
                        }
                    }
                }
            }
        }
    }

    pub fn output_bytes(&self) -> u64 {
        self.output_total
    }

    fn advance_dynamic(
        &mut self,
        dynamic: &mut DynamicState,
        input: &[u8],
        input_pos: &mut usize,
    ) -> Result<DynamicProgress> {
        loop {
            match &mut dynamic.stage {
                DynamicStage::Counts => {
                    let counts = match self.bits.read_bits(input, input_pos, 14) {
                        Some(value) => value,
                        None => return Ok(DynamicProgress::NeedInput),
                    };
                    let literal_count = (counts as usize & 0x1f) + 257;
                    let distance_count = ((counts as usize >> 5) & 0x1f) + 1;
                    let code_length_count = ((counts as usize >> 10) & 0x0f) + 4;
                    dynamic.stage = DynamicStage::CodeLengthLengths {
                        literal_count,
                        distance_count,
                        code_length_count,
                        index: 0,
                        lengths: [0; 19],
                    };
                }
                DynamicStage::CodeLengthLengths {
                    literal_count,
                    distance_count,
                    code_length_count,
                    index,
                    lengths,
                } => {
                    while *index < *code_length_count {
                        let value = match self.bits.read_bits(input, input_pos, 3) {
                            Some(value) => value as u8,
                            None => return Ok(DynamicProgress::NeedInput),
                        };
                        lengths[CODE_LENGTH_ORDER[*index]] = value;
                        *index += 1;
                    }
                    let tree = Huffman::build(lengths, TreeKind::CodeLength, false)?.ok_or(
                        Error::InvalidDeflate(DeflateErrorKind::IncompleteCodeLengthTree),
                    )?;
                    dynamic.stage = DynamicStage::Lengths {
                        literal_count: *literal_count,
                        distance_count: *distance_count,
                        tree,
                        lengths: Vec::with_capacity(*literal_count + *distance_count),
                        progress: HuffmanProgress::default(),
                        pending_symbol: None,
                    };
                }
                DynamicStage::Lengths {
                    literal_count,
                    distance_count,
                    tree,
                    lengths,
                    progress,
                    pending_symbol,
                } => {
                    let required = *literal_count + *distance_count;
                    while lengths.len() < required {
                        let symbol = if let Some(symbol) = pending_symbol.take() {
                            symbol
                        } else {
                            match tree.decode(progress, &mut self.bits, input, input_pos)? {
                                Some(symbol) => symbol,
                                None => return Ok(DynamicProgress::NeedInput),
                            }
                        };
                        match symbol {
                            0..=15 => lengths.push(symbol as u8),
                            16 => {
                                if lengths.is_empty() {
                                    return Err(Error::InvalidDeflate(
                                        DeflateErrorKind::RepeatWithoutPreviousCodeLength,
                                    ));
                                }
                                let extra = match self.bits.read_bits(input, input_pos, 2) {
                                    Some(value) => value as usize,
                                    None => {
                                        *pending_symbol = Some(symbol);
                                        return Ok(DynamicProgress::NeedInput);
                                    }
                                };
                                let count = extra + 3;
                                if lengths.len() + count > required {
                                    return Err(Error::InvalidDeflate(
                                        DeflateErrorKind::CodeLengthRepeatOverrun,
                                    ));
                                }
                                let previous = *lengths.last().unwrap_or(&0);
                                lengths.resize(lengths.len() + count, previous);
                            }
                            17 | 18 => {
                                let (extra_bits, base) =
                                    if symbol == 17 { (3, 3) } else { (7, 11) };
                                let extra = match self.bits.read_bits(input, input_pos, extra_bits)
                                {
                                    Some(value) => value as usize,
                                    None => {
                                        *pending_symbol = Some(symbol);
                                        return Ok(DynamicProgress::NeedInput);
                                    }
                                };
                                let count = base + extra;
                                if lengths.len() + count > required {
                                    return Err(Error::InvalidDeflate(
                                        DeflateErrorKind::CodeLengthRepeatOverrun,
                                    ));
                                }
                                lengths.resize(lengths.len() + count, 0);
                            }
                            _ => {
                                return Err(Error::InvalidDeflate(
                                    DeflateErrorKind::InvalidHuffmanCode,
                                ))
                            }
                        }
                    }

                    let literal_lengths = &lengths[..*literal_count];
                    if literal_lengths.get(256).copied().unwrap_or(0) == 0 {
                        return Err(Error::InvalidDeflate(
                            DeflateErrorKind::EndOfBlockCodeMissing,
                        ));
                    }
                    let literal_tree =
                        Huffman::build(literal_lengths, TreeKind::LiteralLength, false)?.ok_or(
                            Error::InvalidDeflate(DeflateErrorKind::IncompleteLiteralLengthTree),
                        )?;
                    let distance_tree =
                        Huffman::build(&lengths[*literal_count..], TreeKind::Distance, true)?;
                    return Ok(DynamicProgress::Ready(
                        literal_tree,
                        distance_tree,
                        dynamic.final_block,
                    ));
                }
            }
        }
    }

    fn advance_compressed(
        &mut self,
        compressed: &mut CompressedState,
        input: &[u8],
        input_pos: &mut usize,
        output: &mut [u8],
        output_pos: &mut usize,
    ) -> Result<CompressedProgress> {
        loop {
            let at_symbol_boundary = matches!(
                &compressed.work,
                CompressedWork::Symbol(progress) if progress.length == 0
            );
            if at_symbol_boundary {
                if let Some(progress) =
                    self.decode_fast(compressed, input, input_pos, output, output_pos)?
                {
                    return Ok(progress);
                }
            }

            let work = std::mem::replace(
                &mut compressed.work,
                CompressedWork::Symbol(HuffmanProgress::default()),
            );
            match work {
                CompressedWork::Symbol(mut progress) => {
                    let symbol = match compressed.literal.decode(
                        &mut progress,
                        &mut self.bits,
                        input,
                        input_pos,
                    )? {
                        Some(symbol) => symbol,
                        None => {
                            compressed.work = CompressedWork::Symbol(progress);
                            return Ok(CompressedProgress::NeedInput);
                        }
                    };
                    match symbol {
                        0..=255 => {
                            if *output_pos == output.len() {
                                compressed.work = CompressedWork::Literal(symbol as u8);
                                return Ok(CompressedProgress::NeedOutput);
                            }
                            self.emit(symbol as u8, output, output_pos)?;
                            compressed.work = CompressedWork::Symbol(HuffmanProgress::default());
                        }
                        256 => {
                            return Ok(if compressed.final_block {
                                CompressedProgress::Done
                            } else {
                                CompressedProgress::BlockBoundary
                            })
                        }
                        257..=285 => compressed.work = CompressedWork::LengthExtra(symbol),
                        _ => {
                            return Err(Error::InvalidDeflate(
                                DeflateErrorKind::ReservedLiteralLengthSymbol,
                            ))
                        }
                    }
                }
                CompressedWork::LengthExtra(symbol) => {
                    let index = (symbol - 257) as usize;
                    let extra_bits = LENGTH_EXTRA[index];
                    let extra = if extra_bits == 0 {
                        0
                    } else {
                        match self.bits.read_bits(input, input_pos, extra_bits) {
                            Some(value) => value as usize,
                            None => {
                                compressed.work = CompressedWork::LengthExtra(symbol);
                                return Ok(CompressedProgress::NeedInput);
                            }
                        }
                    };
                    let length = LENGTH_BASE[index] as usize + extra;
                    if compressed.distance.is_none() {
                        return Err(Error::InvalidDeflate(DeflateErrorKind::MissingDistanceTree));
                    }
                    compressed.work = CompressedWork::Distance {
                        length,
                        progress: HuffmanProgress::default(),
                    };
                }
                CompressedWork::Distance {
                    length,
                    mut progress,
                } => {
                    let tree = compressed
                        .distance
                        .as_ref()
                        .ok_or(Error::InvalidDeflate(DeflateErrorKind::MissingDistanceTree))?;
                    let symbol =
                        match tree.decode(&mut progress, &mut self.bits, input, input_pos)? {
                            Some(symbol) => symbol,
                            None => {
                                compressed.work = CompressedWork::Distance { length, progress };
                                return Ok(CompressedProgress::NeedInput);
                            }
                        };
                    if symbol >= 30 {
                        return Err(Error::InvalidDeflate(
                            DeflateErrorKind::ReservedDistanceSymbol,
                        ));
                    }
                    compressed.work = CompressedWork::DistanceExtra {
                        length,
                        symbol: symbol as u8,
                    };
                }
                CompressedWork::DistanceExtra { length, symbol } => {
                    let index = symbol as usize;
                    let extra_bits = DISTANCE_EXTRA[index];
                    let extra = if extra_bits == 0 {
                        0
                    } else {
                        match self.bits.read_bits(input, input_pos, extra_bits) {
                            Some(value) => value as usize,
                            None => {
                                compressed.work = CompressedWork::DistanceExtra { length, symbol };
                                return Ok(CompressedProgress::NeedInput);
                            }
                        }
                    };
                    let distance = DISTANCE_BASE[index] as usize + extra;
                    let available_output = self
                        .output_total
                        .checked_add(*output_pos as u64)
                        .ok_or(Error::LimitExceeded("DEFLATE output byte counter"))?;
                    if distance as u64 > available_output || distance > WINDOW_SIZE {
                        return Err(Error::InvalidDeflate(
                            DeflateErrorKind::DistanceBeforeOutputStart,
                        ));
                    }
                    compressed.work = CompressedWork::Copy {
                        distance,
                        remaining: length,
                    };
                }
                CompressedWork::Copy {
                    distance,
                    mut remaining,
                } => {
                    while remaining > 0 {
                        if *output_pos == output.len() {
                            compressed.work = CompressedWork::Copy {
                                distance,
                                remaining,
                            };
                            return Ok(CompressedProgress::NeedOutput);
                        }
                        let copied = self.copy_match(distance, remaining, output, output_pos)?;
                        remaining -= copied;
                    }
                }
                CompressedWork::Literal(byte) => {
                    if *output_pos == output.len() {
                        compressed.work = CompressedWork::Literal(byte);
                        return Ok(CompressedProgress::NeedOutput);
                    }
                    self.emit(byte, output, output_pos)?;
                }
            }
        }
    }

    /// Decodes whole symbols while at least eight input bytes and `FAST_OUTPUT_SLACK` output
    /// bytes remain, keeping the bit buffer in locals. One refill per symbol is enough: after
    /// it at least 48 bits are buffered, and a length/distance pair needs at most
    /// 15 + 5 + 15 + 13 = 48. Returns `None` when the slow path must take the next symbol.
    fn decode_fast(
        &mut self,
        compressed: &CompressedState,
        input: &[u8],
        input_pos: &mut usize,
        output: &mut [u8],
        output_pos: &mut usize,
    ) -> Result<Option<CompressedProgress>> {
        let Some(output_limit) = output.len().checked_sub(FAST_OUTPUT_SLACK) else {
            return Ok(None);
        };
        if self.bits.available > 63 {
            return Ok(None);
        }
        let literal = &*compressed.literal;
        let literal_root = literal.root();
        let distance = compressed.distance.as_deref();
        let distance_root = distance.map(Huffman::root);

        let mut buffer = self.bits.buffer as u64;
        let mut available = self.bits.available as u32;
        let mut fetched = self.bits.fetched_bits;
        let mut in_pos = *input_pos;
        let mut out_pos = *output_pos;

        let outcome = loop {
            if out_pos > output_limit {
                break Ok(None);
            }
            if available < 48 {
                let Some(bytes) = input.get(in_pos..in_pos + 8) else {
                    break Ok(None);
                };
                let word = u64::from_le_bytes(bytes.try_into().expect("eight-byte range"));
                let whole_bytes = (63 - available) >> 3;
                let bits = whole_bytes << 3;
                buffer |= (word & ((1u64 << bits) - 1)) << available;
                available += bits;
                fetched = fetched.saturating_add(bits as u64);
                in_pos += whole_bytes as usize;
            }

            let mut entry = literal_root[(buffer & HUFFMAN_ROOT_MASK) as usize];
            if entry == 0 {
                entry = match literal.decode_long(buffer) {
                    Ok(entry) => entry,
                    Err(error) => break Err(error),
                };
            }
            let code_length = (entry >> 9) & 0xf;
            buffer >>= code_length;
            available -= code_length;
            let symbol = (entry & 0x1ff) - 1;
            if symbol < 256 {
                output[out_pos] = symbol as u8;
                out_pos += 1;
                continue;
            }
            if symbol == 256 {
                break Ok(Some(if compressed.final_block {
                    CompressedProgress::Done
                } else {
                    CompressedProgress::BlockBoundary
                }));
            }
            if symbol > 285 {
                break Err(Error::InvalidDeflate(
                    DeflateErrorKind::ReservedLiteralLengthSymbol,
                ));
            }
            let length_extra = (entry >> 22) & 0x7;
            let length =
                ((entry >> 13) & 0x1ff) as usize + (buffer & ((1u64 << length_extra) - 1)) as usize;
            buffer >>= length_extra;
            available -= length_extra;

            let (Some(tree), Some(root)) = (distance, distance_root) else {
                break Err(Error::InvalidDeflate(DeflateErrorKind::MissingDistanceTree));
            };
            let mut entry = root[(buffer & HUFFMAN_ROOT_MASK) as usize];
            if entry == 0 {
                entry = match tree.decode_long(buffer) {
                    Ok(entry) => entry,
                    Err(error) => break Err(error),
                };
            }
            let code_length = (entry >> 9) & 0xf;
            buffer >>= code_length;
            available -= code_length;
            let distance_symbol = ((entry & 0x1ff) - 1) as usize;
            if distance_symbol >= 30 {
                break Err(Error::InvalidDeflate(
                    DeflateErrorKind::ReservedDistanceSymbol,
                ));
            }
            let distance_extra = DISTANCE_EXTRA[distance_symbol] as u32;
            let distance_value = DISTANCE_BASE[distance_symbol] as usize
                + (buffer & ((1u64 << distance_extra) - 1)) as usize;
            buffer >>= distance_extra;
            available -= distance_extra;
            let Some(available_output) = self.output_total.checked_add(out_pos as u64) else {
                break Err(Error::LimitExceeded("DEFLATE output byte counter"));
            };
            if distance_value as u64 > available_output {
                break Err(Error::InvalidDeflate(
                    DeflateErrorKind::DistanceBeforeOutputStart,
                ));
            }
            if let Err(error) = self.copy_match_fast(distance_value, length, output, &mut out_pos) {
                break Err(error);
            }
        };

        self.bits.buffer = buffer as u128;
        self.bits.available = available as u8;
        self.bits.fetched_bits = fetched;
        *input_pos = in_pos;
        *output_pos = out_pos;
        outcome
    }

    fn emit(&mut self, byte: u8, output: &mut [u8], output_pos: &mut usize) -> Result<()> {
        output[*output_pos] = byte;
        *output_pos += 1;
        Ok(())
    }

    fn copy_match(
        &mut self,
        distance: usize,
        remaining: usize,
        output: &mut [u8],
        output_pos: &mut usize,
    ) -> Result<usize> {
        let written = remaining.min(output.len() - *output_pos);
        let start = *output_pos;
        let mut initialized = 0usize;

        if distance == 1 {
            let byte = if start == 0 {
                self.window[self.window_pos.wrapping_sub(1) & WINDOW_MASK]
            } else {
                output[start - 1]
            };
            output[start..start + written].fill(byte);
            initialized = written;
        } else if distance > start {
            let history_len = distance - start;
            let seed_len = written.min(distance);
            let from_history = seed_len.min(history_len);
            if from_history > 0 {
                let source = self.window_pos.wrapping_sub(history_len) & WINDOW_MASK;
                let first = from_history.min(WINDOW_SIZE - source);
                output[start..start + first].copy_from_slice(&self.window[source..source + first]);
                if first < from_history {
                    output[start + first..start + from_history]
                        .copy_from_slice(&self.window[..from_history - first]);
                }
                initialized += from_history;
            }
            if initialized < seed_len {
                let from_output = seed_len - initialized;
                let (before, after) = output.split_at_mut(distance);
                after[..from_output].copy_from_slice(&before[..from_output]);
                initialized += from_output;
            }
        } else {
            let seed_len = written.min(distance);
            let source = start - distance;
            let (before, after) = output.split_at_mut(start);
            after[..seed_len].copy_from_slice(&before[source..source + seed_len]);
            initialized = seed_len;
        }

        while initialized < written {
            let chunk = initialized.min(written - initialized);
            let destination = start + initialized;
            let (before, after) = output.split_at_mut(destination);
            after[..chunk].copy_from_slice(&before[start..start + chunk]);
            initialized += chunk;
        }

        *output_pos += written;
        Ok(written)
    }

    fn copy_match_fast(
        &mut self,
        distance: usize,
        length: usize,
        output: &mut [u8],
        output_pos: &mut usize,
    ) -> Result<()> {
        let start = *output_pos;
        if distance > start {
            let copied = self.copy_match(distance, length, output, output_pos)?;
            debug_assert_eq!(copied, length);
            return Ok(());
        }

        if distance == 1 {
            let byte = output[start - 1];
            output[start..start + length].fill(byte);
            *output_pos += length;
            return Ok(());
        }

        if distance >= 16 {
            // Each 16-byte source chunk ends at or before its destination, so it was already
            // written; up to 15 bytes past the match are scratch inside the reserved slack.
            let source = start - distance;
            let mut copied = 0usize;
            while copied < length {
                let chunk: [u8; 16] = output[source + copied..source + copied + 16]
                    .try_into()
                    .expect("sixteen-byte range");
                output[start + copied..start + copied + 16].copy_from_slice(&chunk);
                copied += 16;
            }
            *output_pos += length;
            return Ok(());
        }

        let rounded_length = (length + 7) & !7;
        let mut initialized = 0usize;
        if distance < 8 {
            output.copy_within(start - distance..start, start);
            initialized = distance;
            while initialized < rounded_length {
                let count = initialized.min(rounded_length - initialized);
                output.copy_within(start..start + count, start + initialized);
                initialized += count;
            }
        }

        while initialized < rounded_length {
            let destination = start + initialized;
            let source = destination - distance;
            output.copy_within(source..source + 8, destination);
            initialized += 8;
        }

        *output_pos += length;
        Ok(())
    }

    fn result(
        &mut self,
        input_consumed: usize,
        output: &[u8],
        status: DeflateStatus,
    ) -> Result<ProcessResult> {
        self.output_total = self
            .output_total
            .checked_add(output.len() as u64)
            .ok_or(Error::LimitExceeded("DEFLATE output byte counter"))?;
        self.commit_output(output);
        Ok(ProcessResult {
            input_consumed,
            output_written: output.len(),
            status,
            bit_position: self.bits.consumed_bits(),
        })
    }

    fn commit_output(&mut self, output: &[u8]) {
        if output.len() >= WINDOW_SIZE {
            self.window
                .copy_from_slice(&output[output.len() - WINDOW_SIZE..]);
            self.window_pos = 0;
            return;
        }
        let first = output.len().min(WINDOW_SIZE - self.window_pos);
        self.window[self.window_pos..self.window_pos + first].copy_from_slice(&output[..first]);
        if first < output.len() {
            self.window[..output.len() - first].copy_from_slice(&output[first..]);
        }
        self.window_pos = (self.window_pos + output.len()) & WINDOW_MASK;
    }

    fn need_input(
        &mut self,
        phase: Phase,
        input_is_final: bool,
        input_pos: usize,
        output: &[u8],
    ) -> Result<ProcessResult> {
        if input_is_final {
            self.phase = Phase::Failed;
            Err(Error::InvalidDeflate(DeflateErrorKind::UnexpectedEof))
        } else {
            self.phase = phase;
            self.result(input_pos, output, DeflateStatus::NeedInput)
        }
    }

    fn fail<T>(&mut self, kind: DeflateErrorKind) -> Result<T> {
        self.phase = Phase::Failed;
        Err(Error::InvalidDeflate(kind))
    }
}

impl Default for DeflateDecoder {
    fn default() -> Self {
        Self::new()
    }
}

struct BitReader {
    buffer: u128,
    available: u8,
    fetched_bits: u64,
}

impl BitReader {
    fn new() -> Self {
        Self {
            buffer: 0,
            available: 0,
            fetched_bits: 0,
        }
    }

    fn read_bits(&mut self, input: &[u8], input_pos: &mut usize, count: u8) -> Option<u32> {
        self.ensure_bits(input, input_pos, count)?;
        let mask = if count == 32 {
            u32::MAX
        } else {
            (1u32 << count) - 1
        };
        let result = self.buffer as u32 & mask;
        self.consume_bits(count);
        Some(result)
    }

    fn peek_bits(&mut self, input: &[u8], input_pos: &mut usize, count: u8) -> Option<u32> {
        self.ensure_bits(input, input_pos, count)?;
        let mask = (1u32 << count) - 1;
        Some(self.buffer as u32 & mask)
    }

    fn ensure_bits(&mut self, input: &[u8], input_pos: &mut usize, count: u8) -> Option<()> {
        while self.available < count {
            if input.len() - *input_pos >= 8 && self.available <= 64 {
                let bytes: [u8; 8] = input[*input_pos..*input_pos + 8]
                    .try_into()
                    .expect("eight-byte range was checked");
                self.buffer |= (u64::from_le_bytes(bytes) as u128) << self.available;
                self.available += 64;
                self.fetched_bits = self.fetched_bits.saturating_add(64);
                *input_pos += 8;
                continue;
            }
            let byte = *input.get(*input_pos)?;
            self.buffer |= (byte as u128) << self.available;
            self.available += 8;
            self.fetched_bits = self.fetched_bits.saturating_add(8);
            *input_pos += 1;
        }
        Some(())
    }

    fn consume_bits(&mut self, count: u8) {
        self.buffer >>= count;
        self.available -= count;
    }

    fn align_to_byte(&mut self) {
        let discard = self.available % 8;
        self.buffer >>= discard;
        self.available -= discard;
    }

    fn consumed_bits(&self) -> u64 {
        self.fetched_bits.saturating_sub(self.available as u64)
    }
}

#[derive(Clone, Copy, Default)]
struct HuffmanProgress {
    code: u16,
    length: u8,
}

struct Huffman {
    kind: TreeKind,
    max_length: u8,
    count: [u16; 16],
    first_code: [u16; 16],
    first_symbol: [u16; 16],
    symbols: Vec<u16>,
    root_table: Vec<u32>,
}

#[derive(Clone, Copy)]
enum TreeKind {
    CodeLength,
    LiteralLength,
    Distance,
}

impl Huffman {
    fn build(lengths: &[u8], kind: TreeKind, allow_empty: bool) -> Result<Option<Self>> {
        let mut count = [0u16; 16];
        let mut max_length = 0u8;
        for &length in lengths {
            if length > 15 {
                return Err(Error::InvalidDeflate(kind.incomplete_kind()));
            }
            if length != 0 {
                count[length as usize] += 1;
                max_length = max_length.max(length);
            }
        }
        if max_length == 0 {
            if allow_empty {
                return Ok(None);
            }
            return Err(Error::InvalidDeflate(kind.incomplete_kind()));
        }

        let mut left = 1i32;
        for &count_at_length in count.iter().take(max_length as usize + 1).skip(1) {
            left = (left << 1) - count_at_length as i32;
            if left < 0 {
                return Err(Error::InvalidDeflate(kind.oversubscribed_kind()));
            }
        }
        let one_code_distance =
            matches!(kind, TreeKind::Distance) && max_length == 1 && count[1] == 1;
        if left > 0 && !one_code_distance {
            return Err(Error::InvalidDeflate(kind.incomplete_kind()));
        }

        let mut first_code = [0u16; 16];
        let mut first_symbol = [0u16; 16];
        let mut code = 0u16;
        let mut symbol_offset = 0u16;
        for bits in 1..=15 {
            code = (code + count[bits - 1]) << 1;
            first_code[bits] = code;
            first_symbol[bits] = symbol_offset;
            symbol_offset += count[bits];
        }

        let mut next_code = first_code;
        let mut symbol_counts = [0u16; 16];
        let mut symbols = vec![0u16; symbol_offset as usize];
        let mut root_table = vec![0u32; HUFFMAN_ROOT_SIZE];
        for (symbol, &length) in lengths.iter().enumerate() {
            if length == 0 {
                continue;
            }
            let length_index = length as usize;
            let code = next_code[length_index];
            next_code[length_index] += 1;
            let symbol_index = first_symbol[length_index] + symbol_counts[length_index];
            symbols[symbol_index as usize] = symbol as u16;
            symbol_counts[length_index] += 1;
            if length > HUFFMAN_ROOT_BITS {
                continue;
            }
            let reversed = reverse_code(code, length);
            let stride = 1usize << length;
            let packed = pack_huffman_entry(length, symbol as u16, kind);
            for index in (reversed..root_table.len()).step_by(stride) {
                root_table[index] = packed;
            }
        }
        Ok(Some(Self {
            kind,
            max_length,
            count,
            first_code,
            first_symbol,
            symbols,
            root_table,
        }))
    }

    fn decode(
        &self,
        progress: &mut HuffmanProgress,
        bits: &mut BitReader,
        input: &[u8],
        input_pos: &mut usize,
    ) -> Result<Option<u16>> {
        if progress.length == 0 {
            if let Some(index) = bits.peek_bits(input, input_pos, HUFFMAN_ROOT_BITS) {
                let packed = self.root_table[index as usize];
                if packed != 0 {
                    let length = ((packed >> 9) & 0xf) as u8;
                    bits.consume_bits(length);
                    return Ok(Some(((packed & 0x1ff) - 1) as u16));
                }
            }
        }
        while progress.length < self.max_length {
            let bit = match bits.read_bits(input, input_pos, 1) {
                Some(bit) => bit as u16,
                None => return Ok(None),
            };
            progress.code = (progress.code << 1) | bit;
            progress.length += 1;
            let length = progress.length as usize;
            let first = self.first_code[length];
            let delta = progress.code.wrapping_sub(first);
            if progress.code >= first && delta < self.count[length] {
                let index = self.first_symbol[length] as usize + delta as usize;
                let symbol = self.symbols[index];
                *progress = HuffmanProgress::default();
                return Ok(Some(symbol));
            }
        }
        Err(Error::InvalidDeflate(DeflateErrorKind::InvalidHuffmanCode))
    }

    fn root(&self) -> &[u32; HUFFMAN_ROOT_SIZE] {
        self.root_table
            .as_slice()
            .try_into()
            .expect("root table has a fixed size")
    }

    /// Decodes a code longer than the root table from the low bits of `buffer`, which must hold
    /// at least `max_length` valid bits. Returns the packed entry, as the root table stores it.
    fn decode_long(&self, buffer: u64) -> Result<u32> {
        let mut code = 0u16;
        for length in 1..=self.max_length {
            code = (code << 1) | ((buffer >> (length - 1)) & 1) as u16;
            let index = length as usize;
            let first = self.first_code[index];
            let delta = code.wrapping_sub(first);
            if code >= first && delta < self.count[index] {
                let symbol = self.symbols[self.first_symbol[index] as usize + delta as usize];
                return Ok(pack_huffman_entry(length, symbol, self.kind));
            }
        }
        Err(Error::InvalidDeflate(DeflateErrorKind::InvalidHuffmanCode))
    }
}

fn pack_huffman_entry(code_length: u8, symbol: u16, kind: TreeKind) -> u32 {
    let mut packed = (symbol as u32 + 1) | ((code_length as u32) << 9);
    if matches!(kind, TreeKind::LiteralLength) && (257..=285).contains(&symbol) {
        let index = (symbol - 257) as usize;
        packed |= (LENGTH_BASE[index] as u32) << 13;
        packed |= (LENGTH_EXTRA[index] as u32) << 22;
    }
    packed
}

fn reverse_code(mut code: u16, length: u8) -> usize {
    let mut reversed = 0usize;
    for _ in 0..length {
        reversed = (reversed << 1) | (code & 1) as usize;
        code >>= 1;
    }
    reversed
}

impl TreeKind {
    fn oversubscribed_kind(self) -> DeflateErrorKind {
        match self {
            Self::CodeLength => DeflateErrorKind::OversubscribedCodeLengthTree,
            Self::LiteralLength => DeflateErrorKind::OversubscribedLiteralLengthTree,
            Self::Distance => DeflateErrorKind::OversubscribedDistanceTree,
        }
    }

    fn incomplete_kind(self) -> DeflateErrorKind {
        match self {
            Self::CodeLength => DeflateErrorKind::IncompleteCodeLengthTree,
            Self::LiteralLength => DeflateErrorKind::IncompleteLiteralLengthTree,
            Self::Distance => DeflateErrorKind::IncompleteDistanceTree,
        }
    }
}

#[allow(clippy::large_enum_variant)] // Avoids allocating decoder state on phase transitions.
enum Phase {
    BlockHeader,
    StoredHeader { final_block: bool },
    StoredData { final_block: bool, remaining: u16 },
    Dynamic(DynamicState),
    Compressed(CompressedState),
    Done,
    Failed,
}

struct DynamicState {
    final_block: bool,
    stage: DynamicStage,
}

impl DynamicState {
    fn new(final_block: bool) -> Self {
        Self {
            final_block,
            stage: DynamicStage::Counts,
        }
    }
}

#[allow(clippy::large_enum_variant)] // Keeps the bounded code-length table inline.
enum DynamicStage {
    Counts,
    CodeLengthLengths {
        literal_count: usize,
        distance_count: usize,
        code_length_count: usize,
        index: usize,
        lengths: [u8; 19],
    },
    Lengths {
        literal_count: usize,
        distance_count: usize,
        tree: Huffman,
        lengths: Vec<u8>,
        progress: HuffmanProgress,
        pending_symbol: Option<u16>,
    },
}

#[allow(clippy::large_enum_variant)] // Keeps the two bounded Huffman tables allocation-free.
enum DynamicProgress {
    NeedInput,
    Ready(Huffman, Option<Huffman>, bool),
}

struct CompressedState {
    literal: Arc<Huffman>,
    distance: Option<Arc<Huffman>>,
    final_block: bool,
    work: CompressedWork,
}

impl CompressedState {
    fn new(literal: Arc<Huffman>, distance: Option<Arc<Huffman>>, final_block: bool) -> Self {
        Self {
            literal,
            distance,
            final_block,
            work: CompressedWork::Symbol(HuffmanProgress::default()),
        }
    }
}

enum CompressedWork {
    Symbol(HuffmanProgress),
    Literal(u8),
    LengthExtra(u16),
    Distance {
        length: usize,
        progress: HuffmanProgress,
    },
    DistanceExtra {
        length: usize,
        symbol: u8,
    },
    Copy {
        distance: usize,
        remaining: usize,
    },
}

enum CompressedProgress {
    NeedInput,
    NeedOutput,
    BlockBoundary,
    Done,
}

fn fixed_trees() -> Result<(Huffman, Huffman)> {
    let mut literal_lengths = vec![0u8; 288];
    literal_lengths[..144].fill(8);
    literal_lengths[144..256].fill(9);
    literal_lengths[256..280].fill(7);
    literal_lengths[280..].fill(8);
    let distance_lengths = vec![5u8; 32];
    let literal = Huffman::build(&literal_lengths, TreeKind::LiteralLength, false)?.ok_or(
        Error::InvalidDeflate(DeflateErrorKind::IncompleteLiteralLengthTree),
    )?;
    let distance = Huffman::build(&distance_lengths, TreeKind::Distance, false)?.ok_or(
        Error::InvalidDeflate(DeflateErrorKind::IncompleteDistanceTree),
    )?;
    Ok((literal, distance))
}

#[cfg(test)]
mod tests {
    use super::{DeflateDecoder, Huffman, TreeKind};
    use std::mem::size_of;

    fn huffman_storage(tree: &Huffman) -> usize {
        size_of::<Huffman>()
            + tree.root_table.capacity() * size_of::<u32>()
            + tree.symbols.capacity() * size_of::<u16>()
    }

    #[test]
    fn fast_match_copy_handles_short_overlaps_and_keeps_logical_length() {
        for distance in 1..=40 {
            for length in 3..=258 {
                let start = 512;
                let rounded_length = (length + 7) & !7;
                let mut output = vec![0u8; start + rounded_length + 16];
                for (index, byte) in output[..start].iter_mut().enumerate() {
                    *byte = (index % 251) as u8;
                }
                let mut expected = output[..start].to_vec();
                for index in 0..length {
                    let byte = expected[start + index - distance];
                    expected.push(byte);
                }

                let mut output_pos = start;
                DeflateDecoder::new()
                    .copy_match_fast(distance, length, &mut output, &mut output_pos)
                    .expect("fast match copy succeeds with reserved slack");

                assert_eq!(output_pos, start + length);
                assert_eq!(&output[..output_pos], expected.as_slice());
            }
        }
    }

    #[test]
    fn bounded_decoder_and_dynamic_tree_storage_stays_under_64_kib() {
        let mut code_lengths = [0u8; 19];
        code_lengths[..16].fill(4);
        let code_tree = Huffman::build(&code_lengths, TreeKind::CodeLength, false)
            .expect("valid code-length tree")
            .expect("non-empty code-length tree");

        let mut literal_lengths = [0u8; 286];
        literal_lengths[..226].fill(8);
        literal_lengths[226..].fill(9);
        let literal_tree = Huffman::build(&literal_lengths, TreeKind::LiteralLength, false)
            .expect("valid literal-length tree")
            .expect("non-empty literal-length tree");

        let mut distance_lengths = [0u8; 30];
        distance_lengths[..2].fill(4);
        distance_lengths[2..].fill(5);
        let distance_tree = Huffman::build(&distance_lengths, TreeKind::Distance, false)
            .expect("valid distance tree")
            .expect("non-empty distance tree");

        let dynamic_build_peak = size_of::<DeflateDecoder>()
            + 2 * size_of::<Huffman>()
            + code_tree.root_table.capacity() * size_of::<u32>()
            + code_tree.symbols.capacity() * size_of::<u16>()
            + literal_tree.root_table.capacity() * size_of::<u32>()
            + literal_tree.symbols.capacity() * size_of::<u16>()
            + distance_tree.root_table.capacity() * size_of::<u32>()
            + distance_tree.symbols.capacity() * size_of::<u16>()
            + (286 + 30) * size_of::<u8>();
        let steady_state = size_of::<DeflateDecoder>()
            + huffman_storage(&literal_tree)
            + huffman_storage(&distance_tree);

        assert!(size_of::<DeflateDecoder>() < 64 * 1024);
        assert!(dynamic_build_peak < 64 * 1024);
        assert!(steady_state < 64 * 1024);
    }
}
