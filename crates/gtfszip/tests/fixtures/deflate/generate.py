#!/usr/bin/env python3
"""Create raw DEFLATE reference streams; malformed cases are hand encoded."""

from __future__ import annotations

import base64
import hashlib
import json
import struct
from pathlib import Path


HERE = Path(__file__).resolve().parent


class BitWriter:
    def __init__(self) -> None:
        self.bits: list[int] = []

    def write(self, value: int, count: int) -> None:
        self.bits.extend((value >> bit) & 1 for bit in range(count))

    def align(self) -> None:
        while len(self.bits) % 8:
            self.bits.append(0)

    def raw(self, data: bytes) -> None:
        self.align()
        for value in data:
            self.write(value, 8)

    def finish(self) -> bytes:
        self.align()
        return bytes(sum(self.bits[start + bit] << bit for bit in range(8)) for start in range(0, len(self.bits), 8))


def reverse_bits(value: int, width: int) -> int:
    result = 0
    for _ in range(width):
        result = (result << 1) | (value & 1)
        value >>= 1
    return result


def canonical_codes(lengths: list[int]) -> dict[int, tuple[int, int]]:
    max_bits = max(lengths, default=0)
    counts = [0] * (max_bits + 1)
    for length in lengths:
        if length:
            counts[length] += 1
    next_code = [0] * (max_bits + 1)
    code = 0
    for width in range(1, max_bits + 1):
        code = (code + counts[width - 1]) << 1
        next_code[width] = code
    result: dict[int, tuple[int, int]] = {}
    for symbol, width in enumerate(lengths):
        if width:
            result[symbol] = (reverse_bits(next_code[width], width), width)
            next_code[width] += 1
    return result


def emit_code(writer: BitWriter, codes: dict[int, tuple[int, int]], symbol: int) -> None:
    code, width = codes[symbol]
    writer.write(code, width)


def fixed_literal_codes() -> dict[int, tuple[int, int]]:
    lengths = [8] * 288
    for symbol in range(0, 144):
        lengths[symbol] = 8
    for symbol in range(144, 256):
        lengths[symbol] = 9
    for symbol in range(256, 280):
        lengths[symbol] = 7
    for symbol in range(280, 288):
        lengths[symbol] = 8
    codes = canonical_codes(lengths)
    # Fixed trees use specified canonical code ranges, not a freshly sorted tree.
    fixed: dict[int, tuple[int, int]] = {}
    for symbol in range(0, 144):
        fixed[symbol] = (reverse_bits(0x30 + symbol, 8), 8)
    for symbol in range(144, 256):
        fixed[symbol] = (reverse_bits(0x190 + symbol - 144, 9), 9)
    for symbol in range(256, 280):
        fixed[symbol] = (reverse_bits(symbol - 256, 7), 7)
    for symbol in range(280, 288):
        fixed[symbol] = (reverse_bits(0xC0 + symbol - 280, 8), 8)
    assert len(codes) == len(fixed)
    return fixed


FIXED_LIT = fixed_literal_codes()
FIXED_DIST = {symbol: (reverse_bits(symbol, 5), 5) for symbol in range(32)}


def fixed_block(writer: BitWriter, final: bool, tokens: list[tuple[str, int, int] | tuple[str, int]]) -> None:
    writer.write(1 if final else 0, 1)
    writer.write(1, 2)  # BTYPE=01, transmitted least-significant bit first.
    for token in tokens:
        if token[0] == "lit":
            emit_code(writer, FIXED_LIT, token[1])
        elif token[0] == "match":
            _, length, distance = token
            length_symbol, length_extra, length_bits = length_code(length)
            emit_code(writer, FIXED_LIT, length_symbol)
            writer.write(length_extra, length_bits)
            distance_symbol, distance_extra, distance_bits = distance_code(distance)
            emit_code(writer, FIXED_DIST, distance_symbol)
            writer.write(distance_extra, distance_bits)
        else:
            raise ValueError(token)
    emit_code(writer, FIXED_LIT, 256)


LENGTH_BASE = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258]
LENGTH_EXTRA_BITS = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0]
DIST_BASE = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577]
DIST_EXTRA_BITS = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13]


def length_code(length: int) -> tuple[int, int, int]:
    for index, base in enumerate(LENGTH_BASE):
        bits = LENGTH_EXTRA_BITS[index]
        maximum = base + ((1 << bits) - 1)
        if base <= length <= maximum:
            return 257 + index, length - base, bits
    raise ValueError(f"invalid length {length}")


def distance_code(distance: int) -> tuple[int, int, int]:
    for index, base in enumerate(DIST_BASE):
        bits = DIST_EXTRA_BITS[index]
        maximum = base + ((1 << bits) - 1)
        if base <= distance <= maximum:
            return index, distance - base, bits
    raise ValueError(f"invalid distance {distance}")


CL_ORDER = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15]
CL_LENGTHS = [0] * 19
for _symbol in (0, 1, 2, 18):
    CL_LENGTHS[_symbol] = 2
CL_CODES = canonical_codes(CL_LENGTHS)


def emit_code_length_sequence(writer: BitWriter, sequence: list[int], codes: dict[int, tuple[int, int]]) -> None:
    index = 0
    while index < len(sequence):
        if sequence[index] == 0:
            end = index
            while end < len(sequence) and sequence[end] == 0:
                end += 1
            run = end - index
            while run >= 11:
                count = min(run, 138)
                emit_code(writer, codes, 18)
                writer.write(count - 11, 7)
                run -= count
            for _ in range(run):
                emit_code(writer, codes, 0)
            index = end
        else:
            emit_code(writer, codes, sequence[index])
            index += 1


def dynamic_block(
    writer: BitWriter,
    *,
    final: bool,
    literal_lengths: list[int],
    distance_lengths: list[int],
    data_symbols: list[int],
    matches: list[tuple[int, int]] | None = None,
) -> None:
    if len(literal_lengths) < 257 or len(literal_lengths) > 286:
        raise ValueError("literal/length count must be 257..286")
    if len(distance_lengths) < 1 or len(distance_lengths) > 32:
        raise ValueError("distance count must be 1..32")
    writer.write(1 if final else 0, 1)
    writer.write(2, 2)  # BTYPE=10.
    writer.write(len(literal_lengths) - 257, 5)
    writer.write(len(distance_lengths) - 1, 5)
    writer.write(18 - 4, 4)
    for symbol in CL_ORDER[:18]:
        writer.write(CL_LENGTHS[symbol], 3)
    emit_code_length_sequence(writer, literal_lengths + distance_lengths, CL_CODES)
    literal_codes = canonical_codes(literal_lengths)
    distance_codes = canonical_codes(distance_lengths)
    for symbol in data_symbols:
        emit_code(writer, literal_codes, symbol)
    for length, distance in matches or []:
        length_symbol, length_extra, length_bits = length_code(length)
        emit_code(writer, literal_codes, length_symbol)
        writer.write(length_extra, length_bits)
        distance_symbol, distance_extra, distance_bits = distance_code(distance)
        emit_code(writer, distance_codes, distance_symbol)
        writer.write(distance_extra, distance_bits)
    emit_code(writer, literal_codes, 256)


def stored_block(writer: BitWriter, final: bool, data: bytes, *, corrupt_nlen: bool = False) -> None:
    writer.write(1 if final else 0, 1)
    writer.write(0, 2)  # BTYPE=00.
    writer.align()
    nlen = (len(data) ^ 0xFFFF) ^ (1 if corrupt_nlen else 0)
    writer.raw(struct.pack("<HH", len(data), nlen) + data)


def raw_fixed_literals(data: bytes) -> bytes:
    writer = BitWriter()
    fixed_block(writer, True, [("lit", value) for value in data])
    return writer.finish()


def emit_dynamic_header_only(lit_lengths: list[int], dist_lengths: list[int], *, cl_lengths: list[int] | None = None) -> bytes:
    writer = BitWriter()
    writer.write(1, 1)
    writer.write(2, 2)
    writer.write(len(lit_lengths) - 257, 5)
    writer.write(len(dist_lengths) - 1, 5)
    writer.write(18 - 4, 4)
    lengths = CL_LENGTHS if cl_lengths is None else cl_lengths
    for symbol in CL_ORDER[:18]:
        writer.write(lengths[symbol], 3)
    emit_code_length_sequence(writer, lit_lengths + dist_lengths, CL_CODES if cl_lengths is None else canonical_codes(lengths))
    return writer.finish()


CASES: list[dict[str, object]] = []


def save_case(
    name: str,
    category: str,
    purpose: str,
    stream: bytes,
    expected: bytes | None,
    expected_result: str,
    error_kind: str | None = None,
) -> None:
    stream_path = HERE / f"{name}.deflate"
    stream_path.write_bytes(stream)
    entry: dict[str, object] = {
        "file": stream_path.name,
        "category": category,
        "purpose": purpose,
        "compressed_bytes": len(stream),
        "compressed_sha256": hashlib.sha256(stream).hexdigest(),
        "expected_result": expected_result,
    }
    if expected is not None:
        output_path = HERE / f"{name}.expected"
        output_path.write_bytes(expected)
        entry.update(
            {
                "expected_output_file": output_path.name,
                "expected_output_bytes": len(expected),
                "expected_output_sha256": hashlib.sha256(expected).hexdigest(),
                "expected_output_base64": base64.b64encode(expected).decode("ascii"),
            }
        )
    elif error_kind is not None:
        entry["expected_error_kind"] = error_kind
    CASES.append(entry)


def generate() -> None:
    CASES.clear()

    overlap = b"A" + b"A" * 258
    writer = BitWriter()
    fixed_block(writer, True, [("lit", ord("A")), ("match", 258, 1)])
    save_case("overlap_distance_1_length_258", "valid", "Maximum match length with distance shorter than length", writer.finish(), overlap, "Decoded bytes equal expected output; exercises overlapping copy and length 258")

    prefix = bytes((index * 73 + index // 19 + 11) & 0xFF for index in range(32768))
    writer = BitWriter()
    fixed_block(writer, True, [("lit", value) for value in prefix] + [("match", 258, 32768)])
    save_case("distance_32768_window_wrap", "valid", "Maximum distance at the 32 KiB ring-window boundary", writer.finish(), prefix + prefix[:258], "Decoded bytes equal 32,768 literal bytes followed by the first 258 bytes repeated at distance 32,768")

    writer = BitWriter()
    stored_block(writer, False, b"stored-")
    fixed_block(writer, False, [("lit", ord("F"))])
    dynamic_lit = [0] * 257
    dynamic_lit[ord("D")] = 1
    dynamic_lit[256] = 1
    dynamic_dist = [1]
    dynamic_block(writer, final=True, literal_lengths=dynamic_lit, distance_lengths=dynamic_dist, data_symbols=[ord("D")])
    save_case("mixed_stored_fixed_dynamic_blocks", "valid", "Stored, fixed-Huffman, and dynamic-Huffman blocks in one stream", writer.finish(), b"stored-FD", "Decoded bytes equal stored-F concatenated with dynamic-D")

    single_distance_lit = [0] * 258
    single_distance_lit[ord("A")] = 1
    single_distance_lit[256] = single_distance_lit[257] = 2
    writer = BitWriter()
    dynamic_block(
        writer,
        final=True,
        literal_lengths=single_distance_lit,
        distance_lengths=[1],
        data_symbols=[ord("A")],
        matches=[(3, 1)],
    )
    save_case("single_distance_code", "valid", "Dynamic block with one one-bit distance code, used by a match", writer.finish(), b"AAAA", "Decoded bytes equal A followed by a length-3 distance-1 match")

    no_distance_lit = [0] * 257
    no_distance_lit[ord("L")] = no_distance_lit[256] = 1
    writer = BitWriter()
    dynamic_block(writer, final=True, literal_lengths=no_distance_lit, distance_lengths=[0], data_symbols=[ord("L")])
    save_case("no_distance_codes", "valid", "Dynamic literal-only block with all distance code lengths zero", writer.finish(), b"L", "Literal-only block completes without constructing or using a distance code")

    writer = BitWriter()
    stored_block(writer, True, b"")
    save_case("empty_stored_stream", "valid", "Valid DEFLATE stream with zero output", writer.finish(), b"", "Stream completes and produces zero bytes")

    malformed = []
    malformed.append(("reserved_block_type", "BTYPE=3 is reserved", BitWriter()))
    malformed[-1][2].write(1, 1)
    malformed[-1][2].write(3, 2)

    # Dynamic header with an over-subscribed code-length alphabet.
    writer = BitWriter()
    writer.write(1, 1); writer.write(2, 2); writer.write(0, 5); writer.write(0, 5); writer.write(0, 4)
    for value in (1, 1, 1, 0):
        writer.write(value, 3)
    malformed.append(("oversubscribed_code_length_tree", "Code-length Huffman tree has three one-bit codes", writer))

    # A one-symbol, one-bit code-length tree is incomplete and cannot encode the tree description.
    writer = BitWriter()
    writer.write(1, 1); writer.write(2, 2); writer.write(0, 5); writer.write(0, 5); writer.write(0, 4)
    for value in (1, 0, 0, 0):
        writer.write(value, 3)
    malformed.append(("incomplete_code_length_tree", "Code-length Huffman tree is incomplete", writer))

    lit_over = [0] * 257
    for symbol in (65, 66, 256):
        lit_over[symbol] = 1
    malformed.append(("oversubscribed_literal_tree", "Literal/length tree has three one-bit codes", BitWriter()))
    malformed[-1][2].raw(emit_dynamic_header_only(lit_over, [1]))

    lit_incomplete = [0] * 257
    lit_incomplete[65] = lit_incomplete[256] = 2
    malformed.append(("incomplete_literal_tree", "Literal/length tree has two two-bit codes", BitWriter()))
    malformed[-1][2].raw(emit_dynamic_header_only(lit_incomplete, [1]))

    lit_valid = [0] * 257
    lit_valid[65] = lit_valid[256] = 1
    malformed.append(("oversubscribed_distance_tree", "Distance tree has three one-bit codes", BitWriter()))
    malformed[-1][2].raw(emit_dynamic_header_only(lit_valid, [1, 1, 1]))
    malformed.append(("incomplete_distance_tree", "Distance tree has two two-bit codes", BitWriter()))
    malformed[-1][2].raw(emit_dynamic_header_only(lit_valid, [2, 2]))

    # Repeat code 16 cannot occur before any previous code length.
    repeat_cl = [0] * 19
    for symbol in (0, 1, 16, 18):
        repeat_cl[symbol] = 2
    writer = BitWriter()
    writer.write(1, 1); writer.write(2, 2); writer.write(0, 5); writer.write(0, 5); writer.write(18 - 4, 4)
    for symbol in CL_ORDER[:18]:
        writer.write(repeat_cl[symbol], 3)
    emit_code(writer, canonical_codes(repeat_cl), 16)
    writer.write(0, 2)
    malformed.append(("repeat_16_without_previous_length", "Repeat code 16 appears before any prior code length", writer))

    repeat_cl_all = [0] * 19
    for symbol, width in ((0, 2), (1, 2), (16, 2), (17, 3), (18, 3)):
        repeat_cl_all[symbol] = width
    repeat_codes = canonical_codes(repeat_cl_all)

    def repeat_overrun(name: str, purpose: str, sequence: list[tuple[int, int, int]]) -> None:
        writer = BitWriter()
        writer.write(1, 1); writer.write(2, 2); writer.write(0, 5); writer.write(0, 5); writer.write(18 - 4, 4)
        for symbol in CL_ORDER[:18]:
            writer.write(repeat_cl_all[symbol], 3)
        for symbol, extra, extra_width in sequence:
            emit_code(writer, repeat_codes, symbol)
            writer.write(extra, extra_width)
        malformed.append((name, purpose, writer))

    repeat_overrun(
        "repeat_16_overruns_code_lengths",
        "Repeat code 16 expands beyond HLIT+HDIST",
        [(18, 127, 7), (18, 108, 7), (16, 0, 2)],
    )
    # 18 repeats of 138 and 118 zeros leave room for only 2; code 17 adds 10.
    repeat_overrun(
        "repeat_17_overruns_code_lengths",
        "Repeat code 17 expands beyond HLIT+HDIST",
        [(18, 127, 7), (18, 107, 7), (17, 7, 3)],
    )
    # 18 repeats of 138 and 112 zeros leave room for only 8; code 18 adds 11.
    repeat_overrun(
        "repeat_18_overruns_code_lengths",
        "Repeat code 18 expands beyond HLIT+HDIST",
        [(18, 127, 7), (18, 101, 7), (18, 0, 7)],
    )

    no_eob_lit = [0] * 257
    no_eob_lit[ord("A")] = 1
    no_eob_writer = BitWriter()
    no_eob_writer.raw(emit_dynamic_header_only(no_eob_lit, [0]))
    malformed.append(("end_of_block_code_missing", "Literal/length tree assigns code length zero to end-of-block symbol 256", no_eob_writer))

    error_kinds = {
        "reserved_block_type": "ReservedBlockType",
        "oversubscribed_code_length_tree": "OversubscribedCodeLengthTree",
        "incomplete_code_length_tree": "IncompleteCodeLengthTree",
        "oversubscribed_literal_tree": "OversubscribedLiteralLengthTree",
        "incomplete_literal_tree": "IncompleteLiteralLengthTree",
        "oversubscribed_distance_tree": "OversubscribedDistanceTree",
        "incomplete_distance_tree": "IncompleteDistanceTree",
        "repeat_16_without_previous_length": "RepeatWithoutPreviousCodeLength",
        "repeat_16_overruns_code_lengths": "CodeLengthRepeatOverrun",
        "repeat_17_overruns_code_lengths": "CodeLengthRepeatOverrun",
        "repeat_18_overruns_code_lengths": "CodeLengthRepeatOverrun",
        "end_of_block_code_missing": "EndOfBlockCodeMissing",
    }
    for name, purpose, writer in malformed:
        save_case(name, "invalid", purpose, writer.finish(), None, "Decoder returns a structural DEFLATE error before unbounded output", error_kinds[name])

    # Fixed-Huffman symbols 286 and 287 are reserved literal/length symbols.
    for symbol in (286, 287):
        writer = BitWriter()
        writer.write(1, 1); writer.write(1, 2)
        emit_code(writer, FIXED_LIT, symbol)
        save_case(f"reserved_literal_length_{symbol}", "invalid", f"Reserved fixed-Huffman literal/length symbol {symbol}", writer.finish(), None, f"Decoder rejects reserved symbol {symbol}", "ReservedLiteralLengthSymbol")

    # Emit length=3 (symbol 257), followed by reserved distance codes 30/31.
    for symbol in (30, 31):
        writer = BitWriter()
        writer.write(1, 1); writer.write(1, 2)
        emit_code(writer, FIXED_LIT, 257)
        emit_code(writer, FIXED_DIST, symbol)
        writer.write(0, 13)
        save_case(f"reserved_distance_{symbol}", "invalid", f"Reserved fixed-Huffman distance symbol {symbol}", writer.finish(), None, f"Decoder rejects reserved distance symbol {symbol}", "ReservedDistanceSymbol")

    # A length/distance pair before any literals points before the output start.
    writer = BitWriter()
    writer.write(1, 1); writer.write(1, 2)
    emit_code(writer, FIXED_LIT, 257)
    emit_code(writer, FIXED_DIST, 0)
    save_case("distance_before_output_start", "invalid", "Back-reference distance exceeds bytes already produced", writer.finish(), None, "Decoder rejects the distance before writing output", "DistanceBeforeOutputStart")

    writer = BitWriter()
    stored_block(writer, True, b"x", corrupt_nlen=True)
    save_case("stored_len_nlen_mismatch", "invalid", "Stored block LEN and NLEN are not one's complements", writer.finish(), None, "Decoder rejects the stored block header", "StoredLengthComplementMismatch")

    save_case("truncated_mid_fixed_block", "invalid", "Stream ends in the middle of a fixed-Huffman symbol", b"\x03", None, "Decoder reports unexpected end of input", "UnexpectedEof")

    (HERE / "manifest.json").write_text(
        json.dumps({"schema_version": 1, "bit_order": "DEFLATE bits are emitted least-significant bit first", "reference_policy": "Committed .deflate and .expected files are the oracle. Do not regenerate and compare in CI; generation may vary with toolchain versions.", "cases": CASES}, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
    )


if __name__ == "__main__":
    generate()
