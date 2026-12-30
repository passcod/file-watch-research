"""Compares `answer` with the real tools. Needs mercurial and breezy from PyPI, grep, and fossil (or FOSSIL).

    compare.py ANSWER CORPUS [random rules for each format]

CORPUS has the directories hg, bzr, darcs, and fossil, with one ignore file in each file."""
import glob, io, json, os, random, re, subprocess, sys, tempfile, warnings
from collections import Counter

warnings.simplefilter("ignore")
import re._parser as sre
from breezy import globbing, ignores
from mercurial import error, match as hgmatch

ANSWER, CORPUS = sys.argv[1:3]
RANDOM = int(sys.argv[3]) if len(sys.argv) > 3 else 3000
FOSSIL = os.environ.get("FOSSIL", "fossil")
random.seed(1)
root = tempfile.mkdtemp()


# What the tools say. None if they refuse the file. Otherwise a function that tells for one name, without the directories above it.
def hg(content, paths):
    name = os.path.join(root, "hgignore")
    open(name, "wb").write(content.encode())
    if not hgmatch.readpatternfile(name.encode(), None):
        return lambda path: False
    try:
        matcher = hgmatch.match(root.encode(), b"", [], [b"include:" + name.encode()])
    except error.Abort:
        return None
    return lambda path: bool(matcher(path.encode()))


def bzr(content, paths):
    globster = globbing.ExceptionGlobster(ignores.parse_ignore_file(io.BytesIO(content.encode())))
    try:
        globster.match("x")
        for one in globster._ignores:
            one.match("x")
    except Exception:
        return None
    return lambda path: globster.match(path) is not None


def darcs(content, paths):
    # Haskell's regex-posix and grep both use the C library's.
    rules = [line for line in content.split("\n") if line.strip() and not line.startswith("#")]
    found = set()
    every = names_in(paths)
    for rule in rules:
        done = subprocess.run(["grep", "-nE", "-e", rule], input="\n".join(every), capture_output=True, text=True, env={"LC_ALL": "C.UTF-8"})
        if done.returncode > 1:
            return None
        found.update(int(line.split(":")[0]) - 1 for line in done.stdout.splitlines())
    names = {every[index] for index in found}
    return lambda path: path in names


def fossil(content, paths):
    if "\0" in content:
        return None
    every = names_in(paths)
    patterns = " ".join(line for line in content.split("\n") if not line.startswith("#"))
    if not patterns.strip(" ,\t") or patterns.startswith("-"):
        return None
    done = subprocess.run([FOSSIL, "test-glob", patterns, *every], capture_output=True, text=True)
    lines = done.stdout.splitlines()[-len(every):]
    names = {path for path, line in zip(every, lines) if not line.startswith("0 ")}
    return lambda path: path in names


def names_in(paths):
    every = {part for path in paths for part in above(path.rstrip("/"))}
    return sorted(every | {path + "x" for path in paths if path.endswith("/")})


def above(path):
    parts = path.split("/")
    return ["/".join(parts[: end + 1]) for end in range(len(parts))]


# Paths that could match.
LETTERS = "abcxyz019._-~#$ A[]{}*?!,+"


def sample(parsed):
    text = ""
    for kind, value in parsed:
        kind = str(kind)
        if kind == "LITERAL":
            text += chr(value)
        elif kind in ("ANY", "NOT_LITERAL"):
            text += random.choice(LETTERS + "//")
        elif kind == "IN":
            text += among(value)
        elif kind in ("MAX_REPEAT", "MIN_REPEAT", "POSSESSIVE_REPEAT"):
            low, high, inside = value
            for _ in range(random.randint(low, min(int(high), low + 3))):
                text += sample(inside)
        elif kind == "SUBPATTERN":
            text += sample(value[3])
        elif kind == "BRANCH":
            text += sample(random.choice(value[1]))
    return text


def among(items):
    negated = str(items[0][0]) == "NEGATE"
    for _ in range(40):
        kind, value = random.choice(items[negated:])
        kind = str(kind)
        if negated or kind == "CATEGORY":
            return random.choice("ab1_./-")
        if kind == "LITERAL":
            return chr(value)
        if kind == "RANGE":
            return chr(random.randint(*value))
    return "a"


def paths_for(expressions, count):
    paths = set()
    for _ in range(count):
        try:
            text = sample(sre.parse(random.choice(expressions)))
        except Exception:
            text = "".join(random.choice("ab/.") for _ in range(4))
        if random.random() < 0.3 and text:
            at = random.randrange(len(text))
            text = text[:at] + random.choice(["", "a", "/", ".", "ab"]) + text[at + 1 :]
        if random.random() < 0.25:
            text = random.choice(["a/", "src/b/", "x"]) + text
        if random.random() < 0.25:
            text += random.choice(["/a", "/b/c.o", "x"])
        if random.random() < 0.2:
            text += "/"
        directory = text.endswith("/")
        parts = [part for part in text.split("/") if part not in ("", ".", "..")]
        path = "/".join(parts)
        if path and len(path) < 200 and "\n" not in path and "\0" not in path and "\r" not in path and path.isascii():
            paths.add(path + "/" * directory)
    return sorted(paths)


def as_regex(format, rule):
    """Only for making paths, so it doesn't have to be exact."""
    if format == "hg":
        return hgmatch._regex(*rule.split(b":", 1), b"(?:/|$)").decode("utf8", "replace")
    if format == "bzr":
        rule = rule.lstrip("!")
        if rule.startswith("RE:"):
            return rule[3:]
        kind = globbing.Globster.pattern_info[globbing.Globster.identify(rule)]
        return kind["translator"](rule)
    if format == "darcs":
        return rule.replace("[:digit:]", "0-9")
    return re.escape(rule).replace("\\*", ".*").replace("\\?", ".").replace("\\[", "[").replace("\\]", "]").strip("'\"")


def expressions(format, content):
    if format == "hg":
        name = os.path.join(root, "expressions")
        open(name, "wb").write(content.encode())
        rules = hgmatch.readpatternfile(name.encode(), None)
        rules = [rule for rule in rules if not rule.startswith((b"include", b"subinclude"))]
    elif format == "bzr":
        rules = list(ignores.parse_ignore_file(io.BytesIO(content.encode())))
    else:
        rules = [line for line in content.split("\n") if line.strip() and not line.startswith("#")]
        if format == "fossil":
            rules = [part for rule in rules for part in re.split("[ ,\t]+", rule) if part]
    return [as_regex(format, rule) for rule in rules] or ["a"]


TOOLS = {"hg": hg, "bzr": bzr, "darcs": darcs, "fossil": fossil}
SHARED = ["a", "b", "ab", ".", "-", "*", "/", "?", "[ab]", "[a-c]", "[^a]", "[!a]", "[]a]", "[", "]", "\\", "\\.", "#", " ", ",", "!", "~", "_"]
GLOBS = ["**", "**/", "*.", "/**/", "{a,b}", "{", "}", "\\*"]
REGEXES = [".*", ".*/", "$", "^", "(^|/)", "(a|b)", "($|/)", "a+", "[0-9]+", "\\d", "\\w*", "(?:a/)?", "a{2}", "(", ")", "|", "[^/]*", "[^/]+", "\\S", "a{", "\\/", "[.a]", "[\\.]", "[a\\-b]"]
OWN = {
    "hg": GLOBS + REGEXES + ["glob:", "re:", "rootglob:", "relglob:", "\\#", "(?i)"],
    "bzr": GLOBS + ["./", "!", "!!", "RE:", "RE:.*", "$", "(a|b)", "\\d"],
    "darcs": REGEXES + ["[[:digit:]]", "[^[:alpha:]]"],
    "fossil": ["**", "'", '"', "'a b'", "{a,b}"],
}


def random_rule(format):
    text = "".join(random.choice(SHARED + OWN[format] * 2) for _ in range(random.randint(1, 5)))
    if format == "hg" and random.random() < 0.5:
        text = "glob:" + text
    if format == "bzr" and random.random() < 0.2:
        text = "RE:" + text
    return text


def compare(name, format, contents, count, shown=6):
    questions = []
    for content in contents:
        try:
            paths = paths_for(expressions(format, content), count)
        except Exception:
            paths = ["a", "b/a"]
        questions.append({"format": format, "content": content, "paths": paths or ["a"]})
    done = subprocess.run([ANSWER], input="\n".join(map(json.dumps, questions)), capture_output=True, text=True, check=True)
    total = Counter()
    examples = {"regex": [], "git": [], "refused": []}
    reasons = Counter()
    for question, answer in zip(questions, map(json.loads, done.stdout.split("\n"))):
        total["files"] += 1
        one = TOOLS[format](question["content"], question["paths"])
        if one is None:
            total["refused by the tool"] += 1
            continue
        if answer["refused"]:
            total["refused here only"] += 1
            examples["refused"].append((question["content"], answer["refused"][0][1].split("\n")[-1]))
            continue
        total["compared"] += 1
        total["paths"] += len(question["paths"])
        wanted = [any(map(one, above(path.rstrip("/")))) for path in question["paths"]]
        total["ignored paths"] += sum(wanted)
        for rule in answer["rules"]:
            total["rules"] += 1
            if "git" in rule:
                total["rules for Git"] += 1
                total["patterns for Git"] += len(rule["git"])
            else:
                reasons[rule["why"]] += 1
        for engine in ("regex", "git"):
            if engine == "git" and not answer["whole"]:
                continue
            total[f"compared with {engine}"] += 1
            wrong = []
            for path, want, got in zip(question["paths"], wanted, answer[engine]):
                # For a directory, it can be known already that everything in it is ignored.
                if want != got and not (path.endswith("/") and got and one(path + "x")):
                    wrong.append((path, want))
            total[f"wrong paths with {engine}"] += len(wrong)
            if wrong:
                total[f"wrong with {engine}"] += 1
                rules = [rule for rule in answer["rules"]]
                examples[engine].append((question["content"][:80], wrong[0], rules[0].get("git") if len(rules) == 1 else ""))
    print(f"\n== {name}")
    for key, value in total.items():
        print(f"  {key}: {value}")
    print("  not for Git:", dict(reasons))
    for kind, some in examples.items():
        for example in sorted(some, key=lambda example: len(example[0]))[:shown]:
            print(f"    {kind}: {str(example)[:260]}")


for format in TOOLS:
    files = [open(name, encoding="utf8", errors="replace").read() for name in sorted(glob.glob(f"{CORPUS}/{format}/*"))]
    files = sorted(set(files))
    compare(f"{format}, real files", format, files, 1500)
    if format == "hg":
        rules = set()
        for content in files:
            name = os.path.join(root, "rules")
            open(name, "wb").write(content.encode())
            for rule in hgmatch.readpatternfile(name.encode(), None):
                kind, text = rule.decode("utf8", "replace").split(":", 1) if b":" in rule else ("", "")
                if kind and text:
                    rules.add(f"{kind}:{text}".replace("#", "\\#"))
    else:
        rules = {line for content in files for line in content.split("\n") if line.strip() and not line.startswith("#")}
    compare(f"{format}, real rules one by one", format, sorted(rules), 60)
    compare(f"{format}, random rules", format, sorted({random_rule(format) for _ in range(RANDOM)}), 40)
