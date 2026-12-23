import subprocess, time, sys, json, psutil
from pathlib import Path
script = Path(sys.argv[1])
cmd=[str(script),sys.argv[2],"--live"] if script.suffix==".exe" else [sys.executable,str(script),sys.argv[2]]
with subprocess.Popen(cmd,stdin=-1,stdout=-1) as p:
    def sample():
        row=p.stdout.readline()
        if not row: raise RuntimeError("capture stopped")
        return json.loads(row)
    print(sample())
    parent=psutil.Process(p.pid)
    procs=[parent,*parent.children(recursive=True)]
    def cpu():
        return sum(sum(q.cpu_times()[:2]) for q in procs)
    for _ in range(60):
        sample()
    first=sample()
    start=time.perf_counter()
    c=cpu()
    n=events=0
    while time.perf_counter()-start<12:
        r=sample()
        n+=1
        events+=len(r["events"])
    dt=time.perf_counter()-start
    used=cpu()-c
    print(dict(fps=(r["count"]-first["count"])/dt,processed=n/dt,seconds=dt,cpu=100*used/dt/psutil.cpu_count(),events=events,ms_cpu=1000*used/(r["count"]-first["count"]),workers=len(procs)))
    p.stdin.close()
    p.wait(6)
