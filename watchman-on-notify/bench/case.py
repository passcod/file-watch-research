"""case.py BIN N: renames a folder back and forth, with changes in it, and checks after each step."""
import os,sys,subprocess,tempfile,time,shutil
sys.path.insert(0,os.environ.get('PYWATCHMAN','.'))
import pywatchman
B=sys.argv[1]; N=int(sys.argv[2]); d=tempfile.mkdtemp(dir='/dev/shm'); env={**os.environ,'WATCHMAN_TRACE':'1'}
err=open(d+'/err','w+')
p=subprocess.Popen([B,'--foreground','--sockname='+d+'/s','--logfile='+d+'/log'],stderr=err,env=env)
while not os.path.exists(d+'/s'): time.sleep(.01)
c=pywatchman.client(sockpath=d+'/s',timeout=20); bad={}
for n in range(N):
    r=f'{d}/r{n}'; os.mkdir(r); os.mkdir(r+'/foo'); c.query('watch',r); at=os.path.getsize(d+'/err')
    def ls():
        out=[]
        for a,ds,fs in os.walk(r): out+=[os.path.relpath(os.path.join(a,x),r) for x in ds+fs if 'cookie' not in x]
        return sorted(out)
    def check(step):
        for t in range(12):
            g=sorted(c.query('query',r,{'fields':['name'],'expression':'exists'})['files'])
            if g==ls(): return True
            time.sleep(.03)
        if step not in bad: print(step,'server',g,'disk',ls()); print('\n'.join('   '+l for l in open(d+'/err').read()[at:].replace(r+'/','').split('\n') if 'Access' not in l and l and 'cookie' not in l))
        bad[step]=bad.get(step,0)+1
    j=lambda *a: os.path.join(r,*a)
    check(0); os.rename(j('foo'),j('FOO')); open(j('FOO','bar'),'w').close()
    if check(1) is None: pass
    else:
        os.rename(j('FOO','bar'),j('FOO','BAR'))
        if check(2):
            os.rename(j('FOO'),j('foo')); 
            if check(3):
                os.mkdir(j('foo','baz')); open(j('foo','baz','file'),'w').close(); check(4)
    c.query('watch-del',r); shutil.rmtree(r)
p.kill(); print(B.split('/')[-2],os.environ.get('WATCHMAN_BELIEF','hint'),'lost at step',bad,'of',N,flush=True)
