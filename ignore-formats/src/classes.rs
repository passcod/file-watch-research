//! Regular expressions of other tools, for the `regex` crate.

/// What a `\` means between brackets.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Flavour {
    /// It escapes, as everywhere else.
    Python,
    /// Itself.
    Posix,
}

/// Everything that means something else, or nothing, in the `regex` crate gets escaped.
pub fn regex(text: &str, flavour: Flavour) -> String {
    let all: Vec<char> = text.chars().collect();
    let mut result = String::new();
    let mut at = 0;
    while at < all.len() {
        match all[at] {
            '\\' => {
                at += 1;
                match all.get(at) {
                    // The start and the end of a word there.
                    Some(sign @ ('<' | '>')) if flavour == Flavour::Python => result.push(*sign),
                    Some('Z') if flavour == Flavour::Python => result += "\\z",
                    Some(other) if !other.is_ascii() => result.push(*other),
                    // Only a few letters are special.
                    Some(other)
                        if flavour == Flavour::Posix
                            && other.is_ascii_alphanumeric()
                            && !"wWsSbB".contains(*other) =>
                    {
                        result.push(*other)
                    }
                    Some(other) => result.extend(['\\', *other]),
                    None => result.push('\\'),
                }
                at += 1;
            }
            '[' => at = class(&all, at, flavour, &mut result),
            '{' if !is_repetition(&all[at..]) => {
                result += "\\{";
                at += 1;
            }
            // From no times.
            '{' if all.get(at + 1) == Some(&',') => {
                result += "{0";
                at += 1;
            }
            other => {
                result.push(other);
                at += 1;
            }
        }
    }
    result
}

fn is_repetition(all: &[char]) -> bool {
    let Some(end) = all.iter().position(|&char| char == '}') else {
        return false;
    };
    let inside = &all[1..end];
    inside.iter().any(char::is_ascii_digit)
        && inside
            .iter()
            .all(|char| char.is_ascii_digit() || *char == ',')
        && inside.iter().filter(|char| **char == ',').count() < 2
}

/// Writes the class at `at`, and returns where it ends. If it isn't closed, that's an error for all.
fn class(all: &[char], mut at: usize, flavour: Flavour, result: &mut String) -> usize {
    result.push('[');
    at += 1;
    if all.get(at) == Some(&'^') {
        result.push('^');
        at += 1;
    }
    let first = at;
    while let Some(&char) = all.get(at) {
        match char {
            ']' if at > first => {
                result.push(']');
                return at + 1;
            }
            '\\' if flavour == Flavour::Python => {
                result.push('\\');
                at += 1;
                if let Some(&escaped) = all.get(at) {
                    if !escaped.is_ascii() {
                        result.pop();
                    }
                    result.push(escaped);
                }
            }
            '[' if flavour == Flavour::Posix && all.get(at + 1) == Some(&':') => {
                let name: String = all[at + 2..]
                    .iter()
                    .take_while(|char| **char != ':')
                    .collect();
                *result += &format!("[:{name}:]");
                at += name.chars().count() + 3;
            }
            '[' | ']' | '\\' | '&' | '~' | '^' => result.extend(['\\', char]),
            // `--` is a difference there.
            '-' if at == first || matches!(all.get(at + 1), Some(']' | '-')) => *result += "\\-",
            other => result.push(other),
        }
        at += 1;
    }
    at
}

/// A class of a glob. The characters are only themselves, apart from ranges.
pub fn glob_class(inside: &[char], negated: bool) -> String {
    let mut result = String::from(if negated { "[^" } else { "[" });
    let escaped = |char: char| {
        if char.is_ascii_punctuation() {
            format!("\\{char}")
        } else {
            char.to_string()
        }
    };
    let mut at = 0;
    while at < inside.len() {
        if let [from, '-', to, ..] = inside[at..] {
            // An empty range matches nothing.
            if from <= to {
                result += &format!("{}-{}", escaped(from), escaped(to));
            }
            at += 3;
        } else {
            result += &escaped(inside[at]);
            at += 1;
        }
    }
    if result.len() == 1 + usize::from(negated) {
        return if negated { "." } else { "[^\\s\\S]" }.into();
    }
    result + "]"
}
