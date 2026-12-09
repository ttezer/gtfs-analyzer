const TABLES: [[u32; 256]; 16] = build_tables();

pub(crate) struct Crc32 {
    state: u32,
}

impl Crc32 {
    pub(crate) fn new() -> Self {
        Self { state: !0u32 }
    }

    #[allow(clippy::chunks_exact_to_as_chunks)] // Keep compatibility with the declared Rust MSRV.
    pub(crate) fn update(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(16);
        for chunk in &mut chunks {
            let first = self.state ^ u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            self.state = TABLES[15][(first & 0xff) as usize]
                ^ TABLES[14][((first >> 8) & 0xff) as usize]
                ^ TABLES[13][((first >> 16) & 0xff) as usize]
                ^ TABLES[12][((first >> 24) & 0xff) as usize]
                ^ TABLES[11][chunk[4] as usize]
                ^ TABLES[10][chunk[5] as usize]
                ^ TABLES[9][chunk[6] as usize]
                ^ TABLES[8][chunk[7] as usize]
                ^ TABLES[7][chunk[8] as usize]
                ^ TABLES[6][chunk[9] as usize]
                ^ TABLES[5][chunk[10] as usize]
                ^ TABLES[4][chunk[11] as usize]
                ^ TABLES[3][chunk[12] as usize]
                ^ TABLES[2][chunk[13] as usize]
                ^ TABLES[1][chunk[14] as usize]
                ^ TABLES[0][chunk[15] as usize];
        }
        for byte in chunks.remainder() {
            let index = ((self.state as u8) ^ byte) as usize;
            self.state = TABLES[0][index] ^ (self.state >> 8);
        }
    }

    pub(crate) fn finalize(&self) -> u32 {
        !self.state
    }
}

const fn build_tables() -> [[u32; 256]; 16] {
    let mut tables = [[0u32; 256]; 16];
    let mut value = 0usize;
    while value < 256 {
        let mut crc = value as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb88320
            } else {
                crc >> 1
            };
            bit += 1;
        }
        tables[0][value] = crc;
        value += 1;
    }
    let mut slice = 1usize;
    while slice < 16 {
        value = 0;
        while value < 256 {
            let previous = tables[slice - 1][value];
            tables[slice][value] = (previous >> 8) ^ tables[0][(previous & 0xff) as usize];
            value += 1;
        }
        slice += 1;
    }
    tables
}

#[cfg(test)]
mod tests {
    use super::Crc32;

    #[test]
    fn matches_ieee_crc32_check_value() {
        let mut crc = Crc32::new();
        crc.update(b"1234");
        crc.update(b"56789");
        assert_eq!(crc.finalize(), 0xcbf43926);
    }
}
