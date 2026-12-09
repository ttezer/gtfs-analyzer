use gtfszip::{FileSource, ZipArchive};
use std::path::Path;

fn main() {
    for argument in std::env::args_os().skip(1) {
        let path = Path::new(&argument);
        let result = FileSource::open(path)
            .map_err(gtfszip::Error::from)
            .and_then(ZipArchive::open);
        match result {
            Ok(archive) => {
                let names = archive
                    .entries()
                    .iter()
                    .map(|entry| {
                        entry
                            .raw_name
                            .iter()
                            .map(|byte| format!("{:02x}", byte))
                            .collect::<String>()
                    })
                    .collect::<Vec<_>>()
                    .join(",");
                println!("OK\t{}\t{}", archive.entries().len(), names);
            }
            Err(_) => println!("ERR"),
        }
    }
}
