"""order.py BIN N: new folder with a file, then one synced query; and a renamed folder, then a file."""
import os,sys,subprocess,tempfile,time,shutil
sys.path.insert(0,os.environ.get('PYWATCHMAN','.'))
import pywatchman
B=sys.argv[1]; N=int(sys.argv[2]); d=tempfile.mkdtemp(dir='/dev/shm'); env={**os.environ,'WATCHMAN_TRACE':'1'}
err=open(d+'/err','w+')
p=subprocess.Popen([B,'--foreground','--sockname='+d+'/s','--logfile='+d+'/log'],stderr=err,env=env)
while not os.path.exists(d+'/s'): time.sleep(.01)
c=pywatchman.client(sockpath=d+'/s',timeout=20)
def new(r): os.mkdir(r+'/dir'); open(r+'/dir/file','w').close(); return ['dir','dir/file']
def ren(r): os.rename(r+'/foo',r+'/FOO'); open(r+'/FOO/bar','w').close(); return ['FOO','FOO/bar']
for case,pre in ((new,None),(ren,'foo')):
    late=lost=0; shown=set()
    for n in range(N):
        r=f'{d}/{case.__name__}{n}'; os.mkdir(r); pre and os.mkdir(r+'/'+pre); c.query('watch',r)
        q=lambda: sorted(c.query('query',r,{'fields':['name'],'expression':'exists'})['files'])
        q(); at=os.path.getsize(d+'/err'); want=case(r); got=q(); kind=None
        if got!=want:
            time.sleep(.2); g2=q()
            kind='late' if g2==want else 'lost'; late+=kind=='late'; lost+=kind=='lost'
        if kind and kind not in shown:
            shown.add(kind); print(case.__name__,kind,got,g2)
            print('\n'.join('   '+l for l in open(d+'/err').read()[at:].replace(r+'/','').split('\n') if 'Access' not in l and l))
        c.query('watch-del',r); shutil.rmtree(r)
    print(B.split('/')[-2],os.environ.get('WATCHMAN_BELIEF','hint'),case.__name__,'late',late,'lost',lost,'of',N,flush=True)
p.kill()
