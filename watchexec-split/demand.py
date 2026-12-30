# Needs rev.json: a list of [name, version, requirement, kind, size] from crates.io's reverse dependencies of notify.
import json,urllib.request,io,tarfile,re,collections
from concurrent.futures import ThreadPoolExecutor
L=json.load(open('rev.json')); limit=3_000_000
P={ # evidence, all in one source file that uses notify
 'own recursion: watches directory by directory while walking':lambda s:'RecursiveMode::NonRecursive' in s and re.search(r'WalkBuilder|WalkDir|walkdir::|read_dir\(',s),
 'the same, and leaves ignored directories out':lambda s:'RecursiveMode::NonRecursive' in s and re.search(r'WalkBuilder|WalkDir|walkdir::|read_dir\(',s) and re.search(r'gitignore|node_modules|filter_entry|is_ignored|should_ignore|ignored_dir|WalkBuilder',s,re.I),
 'gitignore rules next to the watcher':lambda s:re.search(r'GitignoreBuilder|Gitignore\b|WalkBuilder|OverrideBuilder|matched_path_or_any_parents',s),
 'a fixed list of ignored directories':lambda s:re.search(r'"node_modules"|"target"|"\.git"|"/\.git/"',s),
 'mentions the limit of watches':lambda s:re.search(r'max_user_watches|MaxFilesWatch',s),
 'its own debouncing or batching':lambda s:re.search(r'debounce|throttle|coalesc|quiet_period|settle',s,re.I) and not re.search(r'notify_debouncer',s),
 'a Notify debouncer':lambda s:'notify_debouncer' in s,
 'falls back to polling':lambda s:'PollWatcher' in s,
 'handles rescan notices':lambda s:'need_rescan' in s or 'Flag::Rescan' in s,
 'compares content or hashes to skip changes':lambda s:re.search(r'content_hash|blake3|sha256|xxh3|last_hash|hash_file',s,re.I),
 'restarts a process':lambda s:re.search(r'Command::new|\.kill\(\)|ChildStdin|spawn_child',s),
}
def get(x):
    name,ver,_,_,size=x
    if (size or 0)>limit: return None
    for _ in range(3):
        try:
            data=urllib.request.urlopen(urllib.request.Request(f'https://static.crates.io/crates/{name}/{name}-{ver}.crate',headers={'User-Agent':'file-watch-research'}),timeout=60).read(); break
        except Exception: data=None
    if not data: return None
    got=set(); uses=False
    with tarfile.open(fileobj=io.BytesIO(data),mode='r:gz') as t:
        for m in t:
            if m.isfile() and m.name.endswith('.rs') and '/src/' in m.name and m.size<5_000_000:
                s=t.extractfile(m).read().decode('utf8','replace')
                if re.search(r'\bnotify(_debouncer_\w+)?::',s) and re.search(r'Watcher|Debouncer|new_debouncer',s):
                    uses=True
                    for k,f in P.items():
                        if f(s): got.add(k)
    return (name,uses,sorted(got))
with ThreadPoolExecutor(16) as p: R=[r for r in p.map(get,L) if r]
json.dump(R,open('demand.json','w')); U=[r for r in R if r[1]]
print(len(R),'read,',len(U),'use Notify in their source'); c=collections.Counter(k for r in U for k in r[2])
for k in P: print(f'{c[k]:5} {100*c[k]/len(U):4.0f}%  {k}')
