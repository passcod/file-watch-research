use ignore_formats::{Format, git, read};

fn patterns(format: Format, content: &str) -> Vec<Vec<String>> {
    let (rules, refused) = read(format, content.as_bytes());
    assert!(refused.is_empty(), "{refused:?}");
    rules
        .iter()
        .map(|rule| git::patterns(rule).unwrap())
        .collect()
}

#[test]
fn mercurial() {
    let content = "\\.pyc$ # compiled\n^build/\n(^|/)tags$\n^\\.mozconfig\nsyntax: glob\n*.{o,obj}\ndoc/_build/\nre:^a.*b$\n";
    let expected = [
        vec!["*.pyc"],
        vec!["/build/"],
        vec!["tags"],
        vec!["/.mozconfig*"],
        vec!["*.o", "*.obj"],
        vec!["**/doc/_build"],
        vec!["/a*/**/*b", "/a*b"],
    ];
    assert_eq!(patterns(Format::Mercurial, content), expected);
}

#[test]
fn others() {
    let bazaar = "./tags\n*.py[co]\ndoc/*.html\nRE:lib/.*\\.o\n!keep.o\n";
    let expected = [
        vec!["/tags"],
        vec!["*.py[co]"],
        vec!["/doc/*.html"],
        vec!["/lib/**/*.o"],
        vec!["keep.o"],
    ];
    assert_eq!(patterns(Format::Bazaar, bazaar), expected);
    assert_eq!(
        patterns(Format::Fossil, "*.o, 'a b'\nsrc/*.c"),
        [["*.o"], ["/a\\ b"], ["/src/**/*.c"]]
    );
    assert_eq!(
        patterns(Format::Darcs, "(^|/)CVS($|/)\n~$"),
        [["CVS"], ["*~"]]
    );
}

#[test]
fn some_rules_are_not_for_git() {
    let (rules, _) = read(Format::Mercurial, b"^core\\.[0-9]*$");
    assert!(git::patterns(&rules[0]).is_err());
}
