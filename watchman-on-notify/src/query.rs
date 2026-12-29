//! File queries: which files, and what to say about them.

use crate::{
    root::{Clock, Node, View},
    value::Value,
};
use regex::bytes::{Regex, RegexBuilder};
use std::{cmp::Reverse, collections::HashSet, time::Duration};

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Debug, PartialEq)]
pub enum Since {
    Clock(Clock),
    /// Looks like a clock, but not one of ours.
    Unknown,
    Cursor(String),
    Time(i64),
}

impl Since {
    pub fn parse(value: &Value) -> Result<Self> {
        if let Some(time) = value.int() {
            return Ok(Self::Time(time));
        }
        let text = value.text().ok_or("expected a clockspec")?;
        if text.starts_with("n:") {
            return Ok(Self::Cursor(text));
        }
        if let Some(clock) = Clock::parse(&text) {
            return Ok(Self::Clock(clock));
        }
        if text.is_empty() || text.starts_with("c:") {
            return Ok(Self::Unknown);
        }
        Err(format!("invalid clockspec `{text}`"))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Matching {
    ignore_case: bool,
    dotfiles: bool,
    no_escape: bool,
    /// `*` doesn't match a slash.
    paths: bool,
}

#[derive(Clone, Copy, Debug)]
enum Compare {
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
}

impl Compare {
    fn parse(value: Option<&Value>, term: &str) -> Result<Self> {
        Ok(match value.and_then(Value::text).as_deref() {
            Some("eq") => Self::Eq,
            Some("ne") => Self::Ne,
            Some("gt") => Self::Gt,
            Some("ge") => Self::Ge,
            Some("lt") => Self::Lt,
            Some("le") => Self::Le,
            _ => {
                return Err(format!(
                    "integer comparator opname in {term} term is not recognized"
                ));
            }
        })
    }

    fn holds(self, left: i64, right: i64) -> bool {
        match self {
            Self::Eq => left == right,
            Self::Ne => left != right,
            Self::Gt => left > right,
            Self::Ge => left >= right,
            Self::Lt => left < right,
            Self::Le => left <= right,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Time {
    Observed,
    Created,
    Modified,
    Changed,
}

#[derive(Clone, Debug)]
enum Expr {
    Always(bool),
    Exists,
    Empty,
    Not(Box<Self>),
    All(Vec<Self>),
    Any(Vec<Self>),
    Name {
        names: HashSet<Vec<u8>>,
        whole: bool,
        ignore_case: bool,
    },
    Match {
        pattern: Vec<u8>,
        whole: bool,
        how: Matching,
    },
    Pcre {
        regex: Regex,
        whole: bool,
    },
    Type(u8),
    Suffix(HashSet<Vec<u8>>),
    Size(Compare, i64),
    Since(Since, Time),
    DirName {
        directory: Vec<u8>,
        depth: Option<(Compare, i64)>,
        ignore_case: bool,
    },
}

fn base_or_whole(value: Option<&Value>, term: &str) -> Result<bool> {
    match value {
        None => Ok(false),
        Some(value) => match value.text().as_deref() {
            Some("basename") => Ok(false),
            Some("wholename") => Ok(true),
            Some(scope) => Err(format!("Invalid scope '{scope}' for {term} expression")),
            None => Err(format!("Argument 3 to '{term}' must be a string")),
        },
    }
}

pub fn normal(path: &[u8]) -> Vec<u8> {
    let path = path.strip_suffix(b"/").unwrap_or(path);
    let path: Vec<u8> = path
        .iter()
        .map(|&byte| if byte == b'\\' { b'/' } else { byte })
        .collect();
    if path == b"." { vec![] } else { path }
}

impl Expr {
    fn parse(value: &Value, ignore_case: bool) -> Result<Self> {
        let (name, args): (String, &[Value]) = match value {
            Value::Array(values) if values.is_empty() => {
                return Err("first element of an expression must be a string".into());
            }
            Value::Array(values) => (
                values[0]
                    .text()
                    .ok_or("first element of an expression must be a string")?,
                &values[1..],
            ),
            value => (
                value
                    .text()
                    .ok_or("expected array or string for an expression")?,
                &[],
            ),
        };
        let string = |index: usize| -> Result<Vec<u8>> {
            args.get(index)
                .and_then(Value::bytes)
                .map(<[u8]>::to_vec)
                .ok_or_else(|| format!("Argument {} to '{name}' must be a string", index + 2))
        };
        let (plain, insensitive) = match name.as_str() {
            "iname" | "imatch" | "ipcre" | "idirname" => (&name[1..], true),
            _ => (&name[..], ignore_case),
        };
        Ok(match plain {
            "true" => Self::Always(true),
            "false" => Self::Always(false),
            "exists" => Self::Exists,
            "empty" => Self::Empty,
            "not" => {
                let [inner] = args else {
                    return Err("must use [\"not\", expr]".into());
                };
                Self::Not(Self::parse(inner, ignore_case)?.into())
            }
            "allof" | "anyof" => {
                let terms = args
                    .iter()
                    .map(|term| Self::parse(term, ignore_case))
                    .collect::<Result<_>>()?;
                if plain == "allof" {
                    Self::All(terms)
                } else {
                    Self::Any(terms)
                }
            }
            "name" => {
                if args.is_empty() {
                    return Err(format!("Expected array for '{name}' term"));
                }
                if args.len() > 2 {
                    return Err(format!("Invalid number of arguments for '{name}' term"));
                }
                let whole = base_or_whole(args.get(1), &name)?;
                let names = match &args[0] {
                    Value::Array(names) => names
                        .iter()
                        .map(|name| name.bytes())
                        .collect::<Option<Vec<_>>>()
                        .ok_or(format!(
                            "Argument 2 to '{name}' must be either a string or an array of string"
                        ))?,
                    value => vec![value.bytes().ok_or(format!(
                        "Argument 2 to '{name}' must be either a string or an array of string"
                    ))?],
                };
                let names = names.into_iter().map(|name| {
                    let name = normal(name);
                    if insensitive {
                        name.to_ascii_lowercase()
                    } else {
                        name
                    }
                });
                Self::Name {
                    names: names.collect(),
                    whole,
                    ignore_case: insensitive,
                }
            }
            "match" => {
                let whole = base_or_whole(args.get(1), &name)?;
                let flag = |flag| {
                    args.get(2)
                        .and_then(|flags| flags.get(flag))
                        .is_some_and(Value::is_true)
                };
                let how = Matching {
                    ignore_case: insensitive,
                    dotfiles: flag("includedotfiles"),
                    no_escape: flag("noescape"),
                    paths: whole,
                };
                Self::Match {
                    pattern: string(0)?,
                    whole,
                    how,
                }
            }
            "pcre" => {
                let whole = base_or_whole(args.get(1), &name)?;
                let pattern = String::from_utf8_lossy(&string(0)?).into_owned();
                let regex = RegexBuilder::new(&pattern)
                    .case_insensitive(insensitive)
                    .build()
                    .map_err(|_| {
                        format!("invalid pcre: at offset {} in {pattern}", pattern.len())
                    })?;
                Self::Pcre { regex, whole }
            }
            "type" => {
                if args.is_empty() {
                    return Err("\"type\" term requires a type string parameter".into());
                }
                let kind = string(0).map_err(|_| {
                    "First parameter to \"type\" term must be a type string".to_owned()
                })?;
                match kind[..] {
                    [kind] if b"bcdfplsD?".contains(&kind) => Self::Type(kind),
                    _ => {
                        return Err(format!(
                            "invalid type string '{}'",
                            String::from_utf8_lossy(&kind)
                        ));
                    }
                }
            }
            "suffix" => {
                if args.is_empty() {
                    return Err("Expected array for 'suffix' term".into());
                }
                let lower = |value: &Value| value.bytes().map(<[u8]>::to_ascii_lowercase);
                let error = "must use [\"suffix\", \"suffixstring\"] or an array of strings";
                Self::Suffix(match args {
                    [Value::Array(values)] => values
                        .iter()
                        .map(lower)
                        .collect::<Option<_>>()
                        .ok_or(error)?,
                    [value] => [lower(value).ok_or(error)?].into(),
                    _ => return Err(error.into()),
                })
            }
            "size" => {
                let size = args
                    .get(1)
                    .and_then(Value::int)
                    .ok_or("size requires an integer")?;
                Self::Size(Compare::parse(args.first(), "size")?, size)
            }
            "since" => {
                let since = Since::parse(args.first().ok_or("since requires a clockspec")?)?;
                let time = match args.get(1).and_then(Value::text).as_deref() {
                    None | Some("oclock") => Time::Observed,
                    Some("cclock") => Time::Created,
                    Some("mtime") => Time::Modified,
                    Some("ctime") => Time::Changed,
                    Some(field) => {
                        return Err(format!("invalid field name `{field}` for \"since\" term"));
                    }
                };
                if matches!(time, Time::Modified | Time::Changed)
                    && !matches!(since, Since::Time(_))
                {
                    return Err(
                        "field name for the since term requires timestamp value for comparison"
                            .into(),
                    );
                }
                Self::Since(since, time)
            }
            "dirname" => {
                let depth = match args.get(1) {
                    None => None,
                    Some(Value::Array(parts))
                        if parts.first().and_then(Value::text).as_deref() == Some("depth") =>
                    {
                        let depth = parts
                            .get(2)
                            .and_then(Value::int)
                            .ok_or("depth requires an integer")?;
                        Some((Compare::parse(parts.get(1), "dirname")?, depth))
                    }
                    Some(_) => return Err("invalid number of arguments for 'dirname' term".into()),
                };
                Self::DirName {
                    directory: normal(&string(0)?),
                    depth,
                    ignore_case: insensitive,
                }
            }
            _ => return Err(format!("unknown expression term '{name}'")),
        })
    }

    fn matches(&self, name: &[u8], node: &Node, view: &View) -> bool {
        let base = name.rsplit(|&byte| byte == b'/').next().unwrap();
        match self {
            Self::Always(value) => *value,
            Self::Exists => node.exists,
            Self::Empty => {
                node.exists && node.stat.size == 0 && b"f".contains(&node.stat.kind())
                    || node.exists
                        && node.stat.kind() == b'd'
                        && !view.has_children(node_path(name, view))
            }
            Self::Not(inner) => !inner.matches(name, node, view),
            Self::All(terms) => terms.iter().all(|term| term.matches(name, node, view)),
            Self::Any(terms) => terms.iter().any(|term| term.matches(name, node, view)),
            Self::Name {
                names,
                whole,
                ignore_case,
            } => {
                let name = if *whole { name } else { base };
                if *ignore_case {
                    names.contains(&name.to_ascii_lowercase())
                } else {
                    names.contains(name)
                }
            }
            Self::Match {
                pattern,
                whole,
                how,
            } => wildmatch(pattern, if *whole { name } else { base }, *how),
            Self::Pcre { regex, whole } => regex.is_match(if *whole { name } else { base }),
            Self::Type(kind) => node.stat.kind() == *kind,
            Self::Suffix(suffixes) => suffix(base).is_some_and(|suffix| suffixes.contains(&suffix)),
            Self::Size(compare, size) => node.exists && compare.holds(node.stat.size, *size),
            Self::Since(since, time) => match since {
                Since::Time(since) => match time {
                    Time::Observed => node.observed.time >= *since,
                    Time::Created => node.created.time >= *since,
                    Time::Modified => node.stat.mtime.0 >= *since,
                    Time::Changed => node.stat.ctime.0 >= *since,
                },
                Since::Clock(clock) if view.knows(clock) => {
                    let at = if *time == Time::Created {
                        node.created
                    } else {
                        node.observed
                    };
                    at.ticks > clock.ticks
                }
                Since::Cursor(cursor) => {
                    let at = if *time == Time::Created {
                        node.created
                    } else {
                        node.observed
                    };
                    view.cursors
                        .get(cursor)
                        .is_none_or(|ticks| at.ticks > *ticks)
                }
                // Everything is new.
                Since::Clock(_) | Since::Unknown => node.exists,
            },
            Self::DirName {
                directory,
                depth,
                ignore_case,
            } => {
                let (mut directory, mut name) = (directory.clone(), name.to_vec());
                if *ignore_case {
                    directory.make_ascii_lowercase();
                    name.make_ascii_lowercase();
                }
                let rest = if directory.is_empty() {
                    &name[..]
                } else {
                    match name.strip_prefix(&directory[..]) {
                        Some([b'/', rest @ ..]) => rest,
                        _ => return false,
                    }
                };
                let slashes = rest.iter().filter(|&&byte| byte == b'/').count();
                depth.is_none_or(|(compare, depth)| compare.holds(slashes as i64, depth))
            }
        }
    }
}

fn node_path<'a>(name: &'a [u8], _: &View) -> &'a [u8] {
    name
}

fn suffix(base: &[u8]) -> Option<Vec<u8>> {
    let dot = base.iter().rposition(|&byte| byte == b'.')?;
    Some(base[dot + 1..].to_ascii_lowercase())
}

/// Shell patterns, with `**` for any number of directories.
pub fn wildmatch(pattern: &[u8], text: &[u8], how: Matching) -> bool {
    at(pattern, text, how, true)
}

/// `start` is whether `text` starts a name, where a dot has to be matched by itself.
fn at(pattern: &[u8], text: &[u8], how: Matching, start: bool) -> bool {
    let hidden = start && !how.dotfiles && text.first() == Some(&b'.');
    let same = |a: u8, b: u8| {
        if how.ignore_case {
            a.eq_ignore_ascii_case(&b)
        } else {
            a == b
        }
    };
    match pattern {
        [] => text.is_empty(),
        [b'*', b'*', rest @ ..] if how.paths => {
            if let [b'/', rest @ ..] = rest
                && start
            {
                if at(rest, text, how, true) {
                    return true;
                }
                if hidden {
                    return false;
                }
                return text
                    .iter()
                    .position(|&byte| byte == b'/')
                    .is_some_and(|slash| at(pattern, &text[slash + 1..], how, true));
            }
            // Anything, but no hidden names on the way.
            if hidden {
                return false;
            }
            (0..=text.len()).any(|end| {
                let skipped = &text[..end];
                let hides = !how.dotfiles && skipped.windows(2).any(|pair| pair == b"/.");
                !hides && at(rest, &text[end..], how, end > 0 && text[end - 1] == b'/')
            })
        }
        [b'*', rest @ ..] => {
            if hidden {
                return false;
            }
            for end in 0..=text.len() {
                if at(rest, &text[end..], how, false) {
                    return true;
                }
                if how.paths && text.get(end) == Some(&b'/') {
                    return false;
                }
            }
            false
        }
        [b'?', rest @ ..] => match text {
            [b'/', ..] if how.paths => false,
            [_, after @ ..] if !hidden => at(rest, after, how, false),
            _ => false,
        },
        [b'[', rest @ ..] => {
            let Some((&byte, after)) = text.split_first() else {
                return false;
            };
            if hidden || (how.paths && byte == b'/') {
                return false;
            }
            let (negated, mut set) = match rest {
                [b'!' | b'^', rest @ ..] => (true, rest),
                rest => (false, rest),
            };
            let mut found = false;
            let mut first = true;
            loop {
                match set {
                    [] => return false,
                    [b']', rest @ ..] if !first => {
                        return found != negated && at(rest, after, how, byte == b'/');
                    }
                    [from, b'-', to, rest @ ..] if *to != b']' => {
                        found |= (*from..=*to).contains(&byte)
                            || how.ignore_case
                                && ((*from..=*to).contains(&byte.to_ascii_lowercase())
                                    || (*from..=*to).contains(&byte.to_ascii_uppercase()));
                        set = rest;
                    }
                    [one, rest @ ..] => {
                        found |= same(*one, byte);
                        set = rest;
                    }
                }
                first = false;
            }
        }
        [b'\\', literal, rest @ ..] if !how.no_escape => {
            text.split_first().is_some_and(|(byte, after)| {
                same(*literal, *byte) && at(rest, after, how, *byte == b'/')
            })
        }
        [literal, rest @ ..] => text.split_first().is_some_and(|(byte, after)| {
            same(*literal, *byte) && at(rest, after, how, *byte == b'/')
        }),
    }
}

pub const FIELDS: &[&str] = &[
    "atime",
    "atime_f",
    "atime_ms",
    "atime_ns",
    "atime_us",
    "cclock",
    "content.sha1hex",
    "ctime",
    "ctime_f",
    "ctime_ms",
    "ctime_ns",
    "ctime_us",
    "dev",
    "exists",
    "gid",
    "ino",
    "mode",
    "mtime",
    "mtime_f",
    "mtime_ms",
    "mtime_ns",
    "mtime_us",
    "name",
    "new",
    "nlink",
    "oclock",
    "size",
    "symlink_target",
    "type",
    "uid",
];

#[derive(Clone, Debug)]
pub struct Query {
    pub since: Option<Since>,
    suffixes: Option<HashSet<Vec<u8>>>,
    globs: Option<Vec<Vec<u8>>>,
    glob_how: Matching,
    paths: Option<Vec<(Vec<u8>, i64)>>,
    expr: Option<Expr>,
    pub fields: Vec<String>,
    pub relative_root: Option<Vec<u8>>,
    pub sync_timeout: Duration,
    empty_on_fresh: bool,
    omit_changed: bool,
    dedup: bool,
    pub request_id: Option<Value>,
    pub settle: Option<(Duration, Duration)>,
}

pub struct Output {
    pub files: Value,
    pub count: usize,
    pub fresh: bool,
}

impl Query {
    pub fn parse(spec: &Value, ignore_case: bool) -> Result<Self> {
        let Value::Object(_) = spec else {
            return Err("query must be an object".into());
        };
        let flag = |name: &str| match spec.get(name) {
            None => Ok(false),
            Some(value @ (Value::Bool(_) | Value::Int(_))) => Ok(value.is_true()),
            Some(_) => Err(format!("{name} must be a boolean")),
        };
        let ignore_case = match spec.get("case_sensitive") {
            Some(Value::Bool(sensitive)) => !sensitive,
            None => ignore_case,
            Some(_) => return Err("case_sensitive must be a boolean".into()),
        };
        let millis = |name: &str| match spec.get(name) {
            None => Ok(None),
            Some(Value::Int(value)) if *value >= 0 => {
                Ok(Some(Duration::from_millis(*value as u64)))
            }
            Some(_) => Err(format!("{name} must be an integer value >= 0")),
        };
        if let Some(bench) = spec.get("bench")
            && !matches!(bench, Value::Bool(_) | Value::Int(0..=0xffff_ffff))
        {
            return Err(
                "bench must be a boolean or an integer value between 0 and 4294967295".into(),
            );
        }
        let settle = match (millis("settle_period")?, millis("settle_timeout")?) {
            (Some(period), Some(timeout)) => Some((period, timeout)),
            (None, None) => None,
            (Some(_), None) => return Err("settle_period specified without settle_timeout".into()),
            (None, Some(_)) => return Err("settle_timeout specified without settle_period".into()),
        };
        let relative_root = match spec.get("relative_root") {
            None | Some(Value::Null) => None,
            Some(value) => Some(normal(
                value.bytes().ok_or("'relative_root' must be a string")?,
            ))
            .filter(|path| !path.is_empty()),
        };
        let suffixes = match spec.get("suffix") {
            None => None,
            Some(Value::Array(values)) => Some(
                values
                    .iter()
                    .map(|value| value.bytes().map(<[u8]>::to_ascii_lowercase))
                    .collect::<Option<_>>()
                    .ok_or("'suffix' must be a string or an array of strings")?,
            ),
            Some(value) => Some(
                [value
                    .bytes()
                    .ok_or("'suffix' must be a string or an array of strings")?
                    .to_ascii_lowercase()]
                .into(),
            ),
        };
        let globs = match spec.get("glob") {
            None => None,
            Some(value) => {
                let mut globs = vec![];
                for glob in value.array().ok_or("'glob' must be an array")? {
                    let glob = glob.bytes().ok_or("expected json string object")?;
                    if glob.starts_with(b"/") {
                        return Err(format!(
                            "glob `{}` is an absolute path.  All globs must be relative paths",
                            String::from_utf8_lossy(glob)
                        ));
                    }
                    globs.push(glob.to_vec());
                }
                Some(globs)
            }
        };
        let paths = match spec.get("path") {
            None => None,
            Some(value) => {
                let mut paths = vec![];
                for path in value.array().ok_or("'path' must be an array")? {
                    paths.push(match path {
                        Value::Object(_) => {
                            (
                                normal(path.get("path").and_then(Value::bytes).ok_or(
                                    "path object must have a string property named 'path'",
                                )?),
                                path.get("depth").and_then(Value::int).ok_or(
                                    "path object must have an integer property named 'depth'",
                                )?,
                            )
                        }
                        path => (
                            normal(
                                path.bytes()
                                    .ok_or("expected object with 'path' and 'depth' properties")?,
                            ),
                            -1,
                        ),
                    });
                }
                Some(paths)
            }
        };
        let fields = match spec.get("fields") {
            None => ["name", "exists", "new", "size", "mode"]
                .map(String::from)
                .to_vec(),
            Some(value) => {
                let mut fields = vec![];
                for field in value
                    .array()
                    .ok_or("field list must be an array of strings")?
                {
                    let field = field
                        .text()
                        .ok_or("field list must be an array of strings")?;
                    if !FIELDS.contains(&&field[..]) {
                        return Err(format!("unknown field name '{field}'"));
                    }
                    fields.push(field);
                }
                fields
            }
        };
        Ok(Self {
            since: match spec.get("since") {
                Some(Value::Object(_)) => {
                    return Err("root does not support SCM-aware queries".into());
                }
                since => since.map(Since::parse).transpose()?,
            },
            suffixes,
            globs,
            glob_how: Matching {
                ignore_case,
                dotfiles: flag("glob_includedotfiles")?,
                no_escape: flag("glob_noescape")?,
                paths: true,
            },
            paths,
            expr: spec
                .get("expression")
                .map(|expr| Expr::parse(expr, ignore_case))
                .transpose()?,
            fields,
            relative_root,
            sync_timeout: millis("sync_timeout")?.unwrap_or(Duration::from_secs(60)),
            empty_on_fresh: flag("empty_on_fresh_instance")?,
            omit_changed: flag("omit_changed_files")?,
            dedup: flag("dedup_results")?,
            request_id: spec.get("request_id").cloned(),
            settle,
        })
    }

    /// Runs the query. A named cursor moves to now.
    pub fn run(&self, view: &mut View) -> Result<Output> {
        let mut after = 0;
        let mut fresh = true;
        let mut time = None;
        match &self.since {
            Some(Since::Clock(clock)) if view.knows(clock) => {
                (after, fresh) = (clock.ticks, false);
            }
            Some(Since::Cursor(cursor)) => {
                if let Some(&ticks) = view.cursors.get(cursor)
                    && ticks >= view.aged_out
                {
                    (after, fresh) = (ticks, false);
                }
                view.cursors.insert(cursor.clone(), view.ticks);
            }
            Some(Since::Time(since)) => (time, fresh) = (Some(*since), false),
            _ => {}
        }
        let view = &*view;
        if fresh && self.empty_on_fresh && self.since.is_some() {
            return Ok(Output {
                files: Value::Array(vec![]),
                count: 0,
                fresh,
            });
        }

        let prefix = match &self.relative_root {
            None => vec![],
            Some(path) => [path, &b"/"[..]].concat(),
        };
        let mut found: Vec<(&[u8], &Node)> = vec![];
        let all = view
            .nodes
            .iter()
            .filter_map(|(path, node)| Some((path.strip_prefix(&prefix[..])?, node)));
        let generators = [
            self.suffixes.is_some(),
            self.globs.is_some(),
            self.paths.is_some(),
        ];
        let since = self.since.is_some() && !(fresh && generators.contains(&true));
        if since || !generators.contains(&true) {
            match time {
                Some(time) => {
                    found.extend(all.clone().filter(|(_, node)| node.observed.time >= time));
                }
                None if fresh => found.extend(all.clone().filter(|(_, node)| node.exists)),
                None => found.extend(
                    view.since(after)
                        .into_iter()
                        .filter_map(|(path, node)| Some((path.strip_prefix(&prefix[..])?, node))),
                ),
            }
        }
        let alive = all.filter(|(_, node)| node.exists);
        if let Some(suffixes) = &self.suffixes {
            found.extend(
                alive.clone().filter(|(name, _)| {
                    suffix(name).is_some_and(|suffix| suffixes.contains(&suffix))
                }),
            );
        }
        if let Some(globs) = &self.globs {
            for glob in globs {
                // Only look into the directory that the pattern starts with.
                let literal = glob
                    .iter()
                    .position(|byte| b"*?[\\".contains(byte))
                    .unwrap_or(glob.len());
                let literal = match glob[..literal].iter().rposition(|&byte| byte == b'/') {
                    Some(slash) if !self.glob_how.ignore_case => &glob[..slash],
                    _ => b"",
                };
                let start = [&prefix, literal].concat();
                let start = start.strip_suffix(b"/").unwrap_or(&start);
                found.extend(
                    view.below(start)
                        .filter(|(_, node)| node.exists)
                        .filter_map(|(path, node)| Some((path.strip_prefix(&prefix[..])?, node)))
                        .filter(|(name, _)| wildmatch(glob, name, self.glob_how)),
                );
            }
        }
        for (path, depth) in self.paths.iter().flatten() {
            found.extend(alive.clone().filter(|(name, node)| {
                if path.is_empty() {
                    let slashes = name.iter().filter(|&&byte| byte == b'/').count() as i64;
                    return *depth < 0 || slashes <= *depth;
                }
                match name.strip_prefix(&path[..]) {
                    Some([]) => node.stat.kind() != b'd',
                    Some([b'/', rest @ ..]) => {
                        let slashes = rest.iter().filter(|&&byte| byte == b'/').count() as i64;
                        *depth < 0 || slashes <= *depth
                    }
                    _ => false,
                }
            }));
        }
        if let Some(expr) = &self.expr {
            found.retain(|(name, node)| expr.matches(name, node, view));
        }
        if self.dedup || self.globs.is_some() {
            let mut seen = HashSet::new();
            found.retain(|(name, _)| seen.insert(*name));
        }
        // The newest first.
        found.sort_by_key(|(_, node)| Reverse(node.observed.ticks));

        let count = found.len();
        if self.omit_changed {
            return Ok(Output {
                files: Value::Array(vec![]),
                count,
                fresh,
            });
        }
        let is_new = |node: &Node| match time {
            Some(time) => node.created.time >= time,
            None => fresh || node.created.ticks > after,
        };
        let files = found
            .iter()
            .map(|(name, node)| {
                let field = |field: &String| {
                    let path = [&prefix, *name].concat();
                    view.field(field, name, &path, node, is_new(node))
                };
                match &self.fields[..] {
                    [one] => field(one),
                    fields => Value::Object(
                        fields
                            .iter()
                            .map(|name| (name.clone(), field(name)))
                            .collect(),
                    ),
                }
            })
            .collect();
        Ok(Output {
            files: Value::Array(files),
            count,
            fresh,
        })
    }
}

/// The older pattern syntax, of `find`, `since`, and `trigger`, as an expression. Returns how many
/// arguments it took.
pub fn simple(args: &[Value], first: usize) -> Result<(Option<Value>, usize)> {
    let (mut include, mut exclude) = (vec![], vec![]);
    let (mut including, mut negated, mut term) = (true, false, "match");
    let mut used = 0;
    for (index, arg) in args.iter().enumerate() {
        let text = arg
            .bytes()
            .ok_or_else(|| format!("rule @ position {} is not a string value", first + index))?;
        used = index + 1;
        match text {
            b"--" => break,
            b"-X" => including = false,
            b"-I" => including = true,
            b"!" => negated = true,
            b"-p" => term = "pcre",
            b"-P" => term = "ipcre",
            _ => {
                let mut expr = Value::Array(vec![term.into(), arg.clone(), "wholename".into()]);
                if negated {
                    expr = Value::Array(vec!["not".into(), expr]);
                }
                if including {
                    &mut include
                } else {
                    &mut exclude
                }
                .push(expr);
                (negated, term) = (false, "match");
            }
        }
    }
    let any = |mut terms: Vec<Value>| {
        terms.insert(0, "anyof".into());
        Value::Array(terms)
    };
    let expr = match (include.is_empty(), exclude.is_empty()) {
        (true, true) => None,
        (false, true) => Some(any(include)),
        (true, false) => Some(Value::Array(vec!["not".into(), any(exclude)])),
        (false, false) => Some(Value::Array(vec![
            "allof".into(),
            Value::Array(vec!["not".into(), any(exclude)]),
            any(include),
        ])),
    };
    Ok((expr, used))
}
