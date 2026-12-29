"""perf.py BIN [N]: one server on a tree of 20,000 folders and 100,000 files."""
import os,sys,subprocess,tempfile,time,shutil,statistics as st
sys.path.insert(0,os.environ.get('PYWATCHMAN','.'))
import pywatchman
B=sys.argv[1]; tree='/dev/shm/perf-tree'
if not os.path.exists(tree):
    for a in range(20):
        for b in range(1000):
            p=f'{tree}/d{a}/e{b}'; os.makedirs(p)
            for f in range(5): open(f'{p}/f{f}.'+('c' if f==0 else 'txt'),'w').close()
d=tempfile.mkdtemp(dir='/dev/shm'); log=open(d+'/err','w')
start=time.time()
p=subprocess.Popen([B,'--foreground','--no-save-state','--sockname='+d+'/s','--logfile='+d+'/log','--pidfile='+d+'/pid'],stderr=log,stdout=log)
while not os.path.exists(d+'/s'): time.sleep(.002)
c=None
while c is None:
    try: c=pywatchman.client(sockpath=d+'/s',timeout=60); c.query('version')
    except Exception: c=None; time.sleep(.005)
def cpu():
    f=open(f'/proc/{p.pid}/stat').read().rsplit(')',1)[1].split(); return (int(f[11])+int(f[12]))/os.sysconf('SC_CLK_TCK')
def ms(f,n):
    out=[]
    for i in range(n):
        t=time.perf_counter(); f(i); out.append((time.perf_counter()-t)*1000)
    return f'{st.median(out):8.2f} ms (worst {max(out):.1f})'
t=time.time(); c.query('watch',tree); n=len(c.query('query',tree,{'fields':['name']})['files'])
print(f'  ready, {n} entries: {(time.time()-t)*1000:8.0f} ms, cpu {cpu():.2f} s')
mem=[l.split()[1] for l in open(f'/proc/{p.pid}/status') if l.startswith('VmRSS')][0]; print(f'  memory            {int(mem)/1024:8.0f} MB')
print('  clock with sync   ',ms(lambda i:c.query('clock',tree,{'sync_timeout':5000}),200))
clock=[c.query('clock',tree)['clock']]
def since(i):
    open(f'{tree}/d3/e{i}/f1.txt','w').write('x'); r=c.query('query',tree,{'since':clock[0],'fields':['name']}); clock[0]=r['clock']; assert [f'd3/e{i}/f1.txt']==[x for x in r['files'] if 'e' in x and x.endswith('txt')],r['files']
print('  write, then since ',ms(since,200))
print('  since, no sync    ',ms(lambda i:c.query('query',tree,{'since':clock[0],'fields':['name'],'sync_timeout':0}),300))
print('  suffix c, 20,000  ',ms(lambda i:c.query('query',tree,{'suffix':['c'],'fields':['name'],'sync_timeout':0}),10))
print('  everything, 5 flds',ms(lambda i:c.query('query',tree,{'fields':['name','size','mtime_ms','exists','type'],'sync_timeout':0}),5))
print('  one glob          ',ms(lambda i:c.query('query',tree,{'glob':['d7/e1*/*.c'],'fields':['name'],'sync_timeout':0}),20))
s=pywatchman.client(sockpath=d+'/s',timeout=20); s.query('subscribe',tree,'x',{'fields':['name'],'since':c.query('clock',tree)['clock']}); 
def sub(i):
    open(f'{tree}/d4/e{i}/f2.txt','w').write('x')
    while True:
        r=s.receive()
        if any(x==f'd4/e{i}/f2.txt' for x in r.get('files',[])): return
time.sleep(.3); s.getSubscription('x')
print('  write to notice   ',ms(lambda i:(sub(i)),100))
s.query('unsubscribe',tree,'x')
os.mkdir(tree+'/burst'); t=time.time(); a=cpu()
for i in range(20000): open(f'{tree}/burst/{i}','w').close()
w=time.time()-t; r=c.query('query',tree,{'path':['burst'],'fields':['name']}); print(f"  20,000 new files   {(time.time()-t)*1000:8.0f} ms, of which writing {w*1000:.0f}, saw {len(r['files'])}, cpu {cpu()-a:.2f} s")
t=time.time(); shutil.rmtree(tree+'/burst'); r=c.query('query',tree,{'path':['burst'],'fields':['name'],'expression':'exists'}); print(f"  removing them      {(time.time()-t)*1000:8.0f} ms, left {len(r['files'])}")
p.terminate(); p.wait()
