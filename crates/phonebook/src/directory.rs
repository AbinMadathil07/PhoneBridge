//! Finds the contact for a phone number, however each side wrote it: with or
//! without the country code, a leading 0, spaces or dashes.

use crate::Contact;

/// Numbers this long or longer may match the end of a longer number, the same
/// number written with a country or area code. Shorter ones must be exact.
const MIN_SUFFIX_DIGITS: usize = 7;

#[derive(Debug, Clone, Default)]
pub struct Directory {
    /// Sorted by name.
    contacts: Vec<Contact>,
    /// Each number's key and the contact it belongs to.
    keys: Vec<(String, usize)>,
}

impl Directory {
    pub fn new(mut contacts: Vec<Contact>) -> Self {
        contacts.sort_by_cached_key(|contact| contact.name.to_lowercase());
        let keys = contacts
            .iter()
            .enumerate()
            .flat_map(|(index, contact)| {
                contact.numbers.iter().map(move |number| (number_key(&number.number), index))
            })
            .filter(|(key, _)| !key.is_empty())
            .collect();
        Self { contacts, keys }
    }

    pub fn contacts(&self) -> &[Contact] {
        &self.contacts
    }

    pub fn len(&self) -> usize {
        self.contacts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.contacts.is_empty()
    }

    /// The name of the contact whose number matches best: an exact match
    /// beats one that only shares the last digits.
    pub fn name_for(&self, number: &str) -> Option<&str> {
        let key = number_key(number);
        if key.is_empty() {
            return None;
        }
        let mut best: Option<(Score, usize)> = None;
        for (candidate, index) in &self.keys {
            if let Some(score) = match_score(&key, candidate) {
                if best.is_none_or(|(top, _)| score > top) {
                    best = Some((score, *index));
                }
            }
        }
        best.map(|(_, index)| self.contacts[index].name.as_str())
    }
}

/// Digits in common, then whether the numbers are identical.
type Score = (usize, bool);

/// Digits only, without leading zeros, so "+91 98123 45678", "0091 98123
/// 45678" and "098123 45678" all end the same way.
fn number_key(number: &str) -> String {
    let digits: String = number.chars().filter(char::is_ascii_digit).collect();
    digits.trim_start_matches('0').to_owned()
}

fn match_score(a: &str, b: &str) -> Option<Score> {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let exact = short == long;
    let matches = exact || (short.len() >= MIN_SUFFIX_DIGITS && long.ends_with(short));
    matches.then_some((short.len(), exact))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ContactNumber;

    fn contact(name: &str, numbers: &[&str]) -> Contact {
        Contact {
            name: name.to_owned(),
            numbers: numbers
                .iter()
                .map(|n| ContactNumber { number: (*n).to_owned(), label: None })
                .collect(),
        }
    }

    fn directory() -> Directory {
        Directory::new(vec![
            contact("Ravi", &["098123 45678"]),
            contact("asha", &["+91 70123-45678", "080 2345 6789"]),
            contact("Helpline", &["121"]),
            contact("London office", &["+44 20 7946 0958"]),
        ])
    }

    #[test]
    fn matches_numbers_written_differently() {
        let directory = directory();
        assert_eq!(directory.name_for("+919812345678"), Some("Ravi"));
        assert_eq!(directory.name_for("9812345678"), Some("Ravi"));
        assert_eq!(directory.name_for("00917012345678"), Some("asha"));
        assert_eq!(directory.name_for("+91 80 2345 6789"), Some("asha"));
        assert_eq!(directory.name_for("020 7946 0958"), Some("London office"));
    }

    #[test]
    fn short_numbers_must_match_exactly() {
        let directory = directory();
        assert_eq!(directory.name_for("121"), Some("Helpline"));
        assert_eq!(directory.name_for("+91 98765 40121"), None);
        assert_eq!(directory.name_for("45678"), None);
        assert_eq!(directory.name_for(""), None);
        assert_eq!(directory.name_for("Private"), None);
    }

    #[test]
    fn exact_match_beats_shared_ending() {
        let directory = Directory::new(vec![
            contact("Shared ending", &["9812345678"]),
            contact("Exact", &["+91 98123 45678"]),
        ]);
        assert_eq!(directory.name_for("+919812345678"), Some("Exact"));
        assert_eq!(directory.name_for("9812345678"), Some("Shared ending"));
    }

    #[test]
    fn sorts_by_name() {
        let directory = directory();
        let names: Vec<&str> = directory.contacts().iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["asha", "Helpline", "London office", "Ravi"]);
        assert_eq!(directory.len(), 4);
        assert!(!directory.is_empty());
        assert!(Directory::default().is_empty());
    }
}
