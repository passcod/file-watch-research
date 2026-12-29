import subprocess,sys,os
from collections import OrderedDict
for repo in sys.argv[1:]:
    log=subprocess.run(["git","-C",repo,"log","--reverse","--no-merges","--name-only","--no-renames","--format=format:@"],capture_output=True,text=True).stdout
    commits=[[l for l in c.split("\n") if l] for c in log.split("@")[1:]]
    commits=[c for c in commits if 0<len(c)<=50]
    if len(commits)<200: print(repo,"too short",len(commits)); continue
    dirs=len({os.path.dirname(f) for f in subprocess.run(["git","-C",repo,"ls-files"],capture_output=True,text=True).stdout.split("\n")})
    out=[]
    for part in (0.02,0.05,0.10):
        n=max(1,round(dirs*part)); recent=OrderedDict(); hit=tot=0
        for i,c in enumerate(commits):
            ds={os.path.dirname(f) for f in c}
            if i>100:
                hit+=sum(os.path.dirname(f) in recent for f in c); tot+=len(c)
            for d in ds: recent[d]=1; recent.move_to_end(d)
            while len(recent)>n: recent.popitem(last=False)
        out.append(f"{part:.0%} ({n}): {100*hit/tot:.0f}%")
    print(f"{os.path.basename(repo)}: {len(commits)} commits, {dirs} directories. In the most recent ", "; ".join(out))
