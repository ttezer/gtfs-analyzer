use gtfszip::{FileSource, ZipArchive};
use std::env;
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let path = env::args_os()
        .nth(1)
        .ok_or("usage: bods_stream <feed.zip>")?;
    let archive = ZipArchive::open(FileSource::open(path)?)?;
    let mut buffer = vec![0u8; 64 * 1024];

    for table in ["shapes.txt", "stop_times.txt"] {
        let (index, _) = archive
            .entries()
            .iter()
            .enumerate()
            .find(|(_, entry)| entry.raw_name == table.as_bytes())
            .ok_or_else(|| format!("missing {table}"))?;
        let mut reader = archive.open_entry(index)?;
        let mut newline_count = 0u64;
        let mut byte_count = 0u64;
        let mut last_byte = None;

        loop {
            let count = reader.read_chunk(&mut buffer)?;
            if count == 0 {
                break;
            }
            newline_count += buffer[..count]
                .iter()
                .filter(|&&byte| byte == b'\n')
                .count() as u64;
            byte_count += count as u64;
            last_byte = Some(buffer[count - 1]);
        }

        let verification = reader.finish()?;
        let rows = newline_count + u64::from(last_byte.is_some_and(|byte| byte != b'\n'));
        println!(
            "{table}\tbytes={}\trows={rows}\tcrc32={:08x}",
            verification.uncompressed_bytes, verification.crc32
        );
        if byte_count != verification.uncompressed_bytes {
            return Err(format!("byte count mismatch for {table}").into());
        }
    }

    Ok(())
}
