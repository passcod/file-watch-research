"""Asks the programs themselves about real directories: hg status, brz add, and fossil extras.

    real.py ANSWER CORPUS"""
import glob, json, os, random, subprocess, sys, tempfile
from collections import Counter

ANSWER, CORPUS = sys.argv[1:3]
FOSSIL = os.environ.get("FOSSIL", "fossil")
random.seed(3)
home = tempfile.mkdtemp()
os.environ.update(HOME=home, BRZ_HOME=home, BZR_HOME=home, HGRCPATH="", BRZ_EMAIL="a <a@a>", XDG_CONFIG_HOME=home + "/config")
# Without this, Bazaar has rules of its own.
for place in ("config/breezy", "breezy", ".config/breezy"):
    os.makedirs(f"{home}/{place}", exist_ok=True)
    open(f"{home}/{place}/ignore", "w").close()


def run(where, *command):
    return subprocess.run(command, cwd=where, capture_output=True, text=True)


def guess(content):
    """Names that are close to the rules."""
    for line in content.split("\n"):
        line = line.strip().lstrip("!^").rstrip("$")
        for old, new in [("RE:", ""), ("(^|/)", ""), ("($|/)", ""), ("\\", ""), (".*", "zz"), ("**/", "k/"), ("*", random.choice(["q", ""])), ("?", "w"), ("[oc]", "c"), ("[co]", "o"), ("./", "")]:
            line = line.replace(old, new)
        parts = [part for part in line.split("/") if part.strip() and part not in (".", "..") and not part.startswith("#") and part.isascii() and len(part) < 60]
        if parts and not {".hg", ".bzr", ".git", ".svn"} & set(parts):
            yield "/".join(parts)


for format, place in [("hg", ".hgignore"), ("bzr", ".bzrignore"), ("fossil", ".fossil-settings/ignore-glob")]:
    total = Counter()
    for name in sorted(glob.glob(f"{CORPUS}/{format}/*")):
        content = open(name, encoding="utf8", errors="replace").read()
        where = tempfile.mkdtemp()
        os.makedirs(os.path.dirname(f"{where}/{place}"), exist_ok=True)
        open(f"{where}/{place}", "w").write(content)
        made = set()
        for path in guess(content):
            for path in {path, "sub/" + path, path + random.choice(["", "/in", "x", "/a/b"])}:
                try:
                    os.makedirs(os.path.dirname(f"{where}/{path}"), exist_ok=True)
                    open(f"{where}/{path}", "x").close()
                    made.add(path)
                except OSError:
                    pass
        made = sorted(made)
        if format == "hg":
            run(where, "hg", "init")
            done = run(where, "hg", "status", "--ignored", "--no-status", "--print0")
            if done.returncode:
                total["refused by the program"] += 1
                continue
            ignored = set(done.stdout.split("\0"))
        elif format == "bzr":
            run(where, "brz", "init")
            done = run(where, "brz", "add", "--dry-run")
            assert not done.returncode, done.stderr
            added = {line.removeprefix("adding ") for line in done.stdout.splitlines()}
            # Unusual names are in quotes.
            added = {name[1:-1] if name.startswith('"') else name for name in added}
            ignored = set(made) - added
        else:
            run(where, FOSSIL, "init", home + "/repository", "-A", "a")
            opened = run(where, FOSSIL, "open", "--force", "--keep", home + "/repository")
            done = run(where, FOSSIL, "extras", "--dotfiles")
            assert not done.returncode and "sub" in done.stdout, (opened, done)
            ignored = set(made) - set(done.stdout.splitlines())
            os.remove(home + "/repository")
        question = json.dumps({"format": format, "content": content, "paths": made})
        answer = json.loads(subprocess.run([ANSWER], input=question, capture_output=True, text=True, check=True).stdout)
        total["directories"] += 1
        total["files"] += len(made)
        total["ignored files"] += len(ignored & set(made))
        total["without all rules"] += not answer["whole"] or bool(answer["refused"])
        wrong = [path for path, got in zip(made, answer["git"]) if got != (path in ignored)]
        total["wrong"] += len(wrong)
        if wrong:
            print(f"  {os.path.basename(name)}: {[(path, path in ignored) for path in wrong[:4]]} {answer['refused'][:1]}")
    print(format, dict(total))
