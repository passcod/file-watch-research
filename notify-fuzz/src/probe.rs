//! The cases that `probe` tries, which are also compared with the model of FSEvents.

use crate::ops::Op;

/// A name, what is there before, and what is done then.
pub type Case = (&'static str, Vec<Op>, Vec<Op>);

pub fn cases() -> Vec<Case> {
    let mkdir = |path: &str| Op::Mkdir(path.into());
    let write = |path: &str| Op::Write(path.into());
    let remove = |path: &str| Op::Remove(path.into());
    let rename = |from: &str, to: &str| Op::Rename(from.into(), to.into());
    let file = || vec![write("a")];
    let files = || vec![write("a"), write("b")];
    let directory = || vec![mkdir("d"), write("d/f")];
    vec![
        ("create a file", vec![], vec![write("a")]),
        (
            "create a directory and a file in it",
            vec![],
            vec![mkdir("d"), write("d/f")],
        ),
        ("write to a file", file(), vec![write("a")]),
        (
            "delete a file and create it again",
            file(),
            vec![remove("a"), write("a")],
        ),
        (
            "create, delete, and create",
            vec![],
            vec![write("a"), remove("a"), write("a")],
        ),
        ("create and delete", vec![], vec![write("a"), remove("a")]),
        (
            "replace a file by a directory",
            file(),
            vec![remove("a"), mkdir("a")],
        ),
        ("rename a file", file(), vec![rename("a", "b")]),
        ("rename over a file", files(), vec![rename("a", "b")]),
        (
            "rename over a file, then rename it",
            files(),
            vec![rename("a", "b"), rename("b", "c")],
        ),
        (
            "rename a file there and back",
            file(),
            vec![rename("a", "b"), rename("b", "a")],
        ),
        ("rename a directory", directory(), vec![rename("d", "e")]),
        (
            "move a directory into another",
            vec![mkdir("d"), write("d/f"), mkdir("e")],
            vec![rename("d", "e/d")],
        ),
        ("delete a directory", directory(), vec![remove("d")]),
        (
            "create a directory and rename it",
            vec![],
            vec![mkdir("d"), write("d/f"), rename("d", "e")],
        ),
    ]
}
