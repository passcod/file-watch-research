//! Reads the ignore files of Mercurial, Bazaar, Darcs, and Fossil. See the README.
//!
//! Every rule becomes a regular expression, as these tools do it themselves. [`git`] tries to make rules for Git
//! out of that.
use regex_syntax::hir::Hir;

mod classes;
pub mod git;
mod read;

pub use read::read;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// `.hgignore`
    Mercurial,
    /// `.bzrignore`
    Bazaar,
    /// `_darcs/prefs/boring`
    Darcs,
    /// `.fossil-settings/ignore-glob`
    Fossil,
}

/// Where a match has to end. It always starts with the path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// With the path.
    Path,
    /// Anywhere.
    Anywhere,
}

#[derive(Clone, Debug)]
pub struct Rule {
    /// As it's in the file.
    pub text: String,
    /// The regular expression, in the syntax of the `regex` crate.
    pub regex: String,
    pub end: End,
    /// Rules with a higher level win. The order in the file doesn't matter for any of the formats.
    pub level: u8,
    pub ignores: bool,
    /// If `.` is a byte, and not a character.
    pub is_bytes: bool,
}

impl Rule {
    fn whole(&self) -> String {
        match self.end {
            End::Path => format!("^(?:{})$", self.regex),
            End::Anywhere => format!("^(?:{})", self.regex),
        }
    }

    pub fn parsed(&self) -> Result<Hir, String> {
        regex_syntax::ParserBuilder::new()
            .utf8(false)
            .unicode(!self.is_bytes)
            .dot_matches_new_line(true)
            .build()
            .parse(&self.whole())
            .map_err(|error| error.to_string())
    }
}

/// A line that can't be used, and why.
#[derive(Clone, Debug)]
pub struct Refused {
    pub text: String,
    pub why: String,
}

/// Rules that are ready to be asked.
pub struct Rules {
    levels: Vec<(bool, regex::bytes::RegexSet)>,
}

impl Rules {
    /// Rules that aren't valid are left out, and given back.
    pub fn new(rules: &[Rule]) -> (Self, Vec<Refused>) {
        let mut refused = vec![];
        let mut levels = vec![];
        let highest = rules.iter().map(|rule| rule.level).max().unwrap_or(0);
        for level in (0..=highest).rev() {
            let mut ignores = true;
            let mut expressions = vec![];
            for rule in rules.iter().filter(|rule| rule.level == level) {
                ignores = rule.ignores;
                let unicode = if rule.is_bytes { "(?s-u)" } else { "(?s)" };
                let expression = format!("{unicode}{}", rule.whole());
                match regex::bytes::Regex::new(&expression) {
                    Ok(_) => expressions.push(expression),
                    Err(error) => {
                        let why = error.to_string();
                        refused.push(Refused {
                            text: rule.text.clone(),
                            why,
                        });
                    }
                }
            }
            let set = regex::bytes::RegexSet::new(expressions).expect("each is valid");
            levels.push((ignores, set));
        }
        (Self { levels }, refused)
    }

    /// The path is relative, with slashes.
    ///
    /// With `^build/`, it doesn't know that everything in `build` is ignored before it's asked about that.
    pub fn is_ignored(&self, path: &str) -> bool {
        let above = path.match_indices('/').map(|(end, _)| &path[..end]);
        above.chain([path]).any(|path| self.matches(path))
    }

    fn matches(&self, path: &str) -> bool {
        let found = self
            .levels
            .iter()
            .find(|(_, set)| set.is_match(path.as_bytes()));
        found.is_some_and(|(ignores, _)| *ignores)
    }
}
