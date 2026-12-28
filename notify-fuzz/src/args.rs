use std::{fmt::Debug, str::FromStr};

/// Command line options of the form `--name value` or `--flag`.
pub struct Args(Vec<String>);

impl Args {
    pub fn from_env() -> Self {
        Self(std::env::args().skip(1).collect())
    }

    pub fn flag(&mut self, name: &str) -> bool {
        let found = self.0.iter().position(|arg| arg == name);
        found.map(|index| self.0.remove(index)).is_some()
    }

    pub fn value<T: FromStr<Err: Debug>>(&mut self, name: &str, default: T) -> T {
        let Some(index) = self.0.iter().position(|arg| arg == name) else {
            return default;
        };
        self.0.remove(index);
        assert!(index < self.0.len(), "{name} needs a value");
        let value = self.0.remove(index);
        value
            .parse()
            .unwrap_or_else(|err| panic!("bad value for {name}: {value} ({err:?})"))
    }

    /// Call after reading every option.
    pub fn finish(self) {
        assert!(self.0.is_empty(), "unknown arguments: {:?}", self.0);
    }
}
