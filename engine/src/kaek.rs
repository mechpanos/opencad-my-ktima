//! ΚΑΕΚ — the cadastre's parcel code.
//!
//! A parcel's code is twelve characters: twelve digits, or — for parcels of
//! unknown owner and similar special cases — five digits, the Greek letters
//! `ΕΚ`, and five more digits. People type it with spaces, slashes and dashes
//! between the groups, with Latin `EK` instead of the Greek letters, and often
//! paste the longer code of a vertical or horizontal property, which is the
//! parcel's twelve characters followed by more digit groups.

/// The Greek letters the special parcel codes carry in the middle.
const EK: &str = "ΕΚ";

/// The parcel code in the form the cadastre stores it, or `None` when the
/// text cannot be one.
pub fn normalize(raw: &str) -> Option<String> {
    let mut digits_before = String::new();
    let mut digits_after = String::new();
    let mut letters = 0usize;
    for c in raw.trim().chars() {
        match c {
            '0'..='9' if letters == 0 => digits_before.push(c),
            '0'..='9' if letters == 2 => digits_after.push(c),
            // A digit between the two letters is not a code.
            '0'..='9' => return None,
            // Ε / Κ, typed in either alphabet and either case.
            'Ε' | 'ε' | 'E' | 'e' if letters == 0 => letters = 1,
            'Κ' | 'κ' | 'K' | 'k' if letters == 1 => letters = 2,
            ' ' | '\t' | '/' | '-' | '.' | '_' => {}
            _ => return None,
        }
    }
    match letters {
        0 => match digits_before.len() {
            // A property code: the parcel is its first twelve digits.
            n if n >= 12 => Some(digits_before[..12].to_string()),
            // The special form typed without its letters.
            10 => Some(format!(
                "{}{EK}{}",
                &digits_before[..5],
                &digits_before[5..]
            )),
            _ => None,
        },
        2 if digits_before.len() == 5 && digits_after.len() >= 5 => {
            Some(format!("{digits_before}{EK}{}", &digits_after[..5]))
        }
        _ => None,
    }
}

/// The code with Latin letters, for places that cannot carry Greek ones.
pub fn ascii(kaek: &str) -> String {
    kaek.replace('Ε', "E").replace('Κ', "K")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twelve_digits_pass_through() {
        assert_eq!(normalize("060690203004").as_deref(), Some("060690203004"));
    }

    #[test]
    fn separators_between_the_groups_are_dropped() {
        assert_eq!(
            normalize(" 06 069 02 03 004 ").as_deref(),
            Some("060690203004")
        );
        assert_eq!(
            normalize("06-069-02-03-004").as_deref(),
            Some("060690203004")
        );
    }

    #[test]
    fn a_property_code_gives_its_parcel() {
        assert_eq!(
            normalize("06 069 02 03 004 / 0 / 12").as_deref(),
            Some("060690203004")
        );
    }

    #[test]
    fn the_special_form_keeps_greek_letters_whatever_was_typed() {
        for typed in ["06069ΕΚ00012", "06069EK00012", "06069ek00012", "06069 εκ 00012"] {
            assert_eq!(normalize(typed).as_deref(), Some("06069ΕΚ00012"), "{typed}");
        }
    }

    #[test]
    fn ten_digits_are_the_special_form_without_its_letters() {
        assert_eq!(normalize("0606900012").as_deref(), Some("06069ΕΚ00012"));
    }

    #[test]
    fn what_cannot_be_a_code_is_refused() {
        for typed in ["", "12345", "06069020300", "0606Χ0203004", "06069Ε00012", "06069ΕΚ0001", "ΕΚ"] {
            assert_eq!(normalize(typed), None, "{typed}");
        }
    }

    #[test]
    fn ascii_form_swaps_only_the_letters() {
        assert_eq!(ascii("06069ΕΚ00012"), "06069EK00012");
        assert_eq!(ascii("060690203004"), "060690203004");
    }
}
