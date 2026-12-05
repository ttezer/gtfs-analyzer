//! `stop_times.stop_headsign` by CSV line.

use rustc_hash::FxHashMap;
use smol_str::SmolStr;

/// Lines per page. A feed that fills the column has full pages (4 bytes per row); one that uses it
/// on a few rows pays 4 KB for each stretch it touches.
const PAGE: usize = 1024;

/// Headsign texts, stored once, and per CSV line the number of its text.
///
/// A map from line to text took 33 bytes per slot: 2 GB on mdb-1090, where all 47 million rows have
/// a headsign.
#[derive(Debug, Default)]
pub struct StopHeadsigns {
    /// 0 = no headsign, otherwise the position in `texts` plus one.
    pages: Vec<Option<Box<[u32; PAGE]>>>,
    texts: Vec<SmolStr>,
    numbers: FxHashMap<SmolStr, u32>,
}

impl StopHeadsigns {
    pub fn insert(&mut self, line: u32, text: &SmolStr) {
        let number = self.number(text);
        let (page, slot) = (line as usize / PAGE, line as usize % PAGE);
        if self.pages.len() <= page {
            self.pages.resize_with(page + 1, || None);
        }
        self.pages[page].get_or_insert_with(|| Box::new([0; PAGE]))[slot] = number;
    }

    fn number(&mut self, text: &SmolStr) -> u32 {
        if let Some(&number) = self.numbers.get(text) {
            return number;
        }
        self.texts.push(text.clone());
        let number = self.texts.len() as u32;
        self.numbers.insert(text.clone(), number);
        number
    }

    pub fn get(&self, line: u32) -> Option<&SmolStr> {
        let page = self.pages.get(line as usize / PAGE)?.as_ref()?;
        let number = page[line as usize % PAGE];
        self.texts.get((number as usize).checked_sub(1)?)
    }

    /// Adds the headsigns of another part of the file.
    pub fn merge(&mut self, other: Self) {
        let numbers: Vec<u32> = other.texts.iter().map(|text| self.number(text)).collect();
        if self.pages.len() < other.pages.len() {
            self.pages.resize_with(other.pages.len(), || None);
        }
        for (mine, theirs) in self.pages.iter_mut().zip(other.pages) {
            let Some(mut theirs) = theirs else { continue };
            for number in theirs.iter_mut().filter(|number| **number != 0) {
                *number = numbers[*number as usize - 1];
            }
            match mine {
                // Two parts of the file can meet inside a page.
                Some(mine) => {
                    for (mine, number) in mine.iter_mut().zip(*theirs).filter(|(_, number)| *number != 0) {
                        *mine = number;
                    }
                }
                None => *mine = Some(theirs),
            }
        }
    }

    /// Number of lines that have a headsign.
    pub fn filled(&self) -> u64 {
        self.pages
            .iter()
            .flatten()
            .map(|page| page.iter().filter(|number| **number != 0).count() as u64)
            .sum()
    }

    pub fn is_empty(&self) -> bool {
        self.texts.is_empty()
    }

    /// The distinct texts.
    pub fn texts(&self) -> &[SmolStr] {
        &self.texts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_that_meet_inside_a_page_keep_their_lines_and_texts() {
        let rows = |from: u32, to: u32, texts: [&str; 2]| {
            let mut part = StopHeadsigns::default();
            for line in (from..to).filter(|line| line % 3 != 0) {
                part.insert(line, &SmolStr::new(texts[line as usize % 2]));
            }
            part
        };
        let mut all = rows(2, 1500, ["Merkez", "Otogar"]);
        all.merge(rows(1500, 5000, ["Otogar", "Havalimanı"]));
        for line in 0..6000 {
            let texts = if line < 1500 { ["Merkez", "Otogar"] } else { ["Otogar", "Havalimanı"] };
            let expected = ((2..5000).contains(&line) && line % 3 != 0).then(|| texts[line as usize % 2]);
            assert_eq!(all.get(line).map(|t| t.as_str()), expected, "line {line}");
        }
        assert_eq!(all.texts(), ["Merkez", "Otogar", "Havalimanı"]);
        assert!(!all.is_empty() && StopHeadsigns::default().is_empty());
    }

    #[test]
    fn a_few_headsigns_far_apart_touch_only_their_pages() {
        let mut few = StopHeadsigns::default();
        few.insert(60_000_000, &SmolStr::new("A"));
        few.insert(5, &SmolStr::new("B"));
        assert_eq!(few.pages.iter().flatten().count(), 2);
        assert_eq!(few.get(60_000_000).map(|t| t.as_str()), Some("A"));
        assert_eq!(few.get(60_000_001), None);
        assert_eq!(few.get(u32::MAX), None);
    }
}
