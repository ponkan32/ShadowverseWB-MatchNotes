"""Build a local reference database from official Japanese card images."""
from concurrent.futures import ThreadPoolExecutor
import sqlite3, re, json, time, urllib.request as web
from pathlib import Path

import cv2
import numpy as np

ROOT = Path(__file__).resolve().parents[1]
DB=ROOT/"build/notes-cards.sqlite3"
BASE="https://shadowverse-wb.com"
def fetch(path):
    for n in range(3):
        try:
            with web.urlopen(web.Request(BASE+path,headers={"Lang":"ja"}),timeout=20) as r:
                return r.read()
        except Exception:
            if n==2: raise
            time.sleep(1+n)

def download(row):
    cid,name,h=row
    path="/uploads/card_image/jpn/card/"+h+".png"
    try:
        a=cv2.imdecode(np.frombuffer(fetch(path),np.uint8),cv2.IMREAD_COLOR)
        y,x=a.shape[:2]
        half=cv2.resize(a,(x//2,y//2),interpolation=cv2.INTER_AREA)
        return (cid,name,h,BASE+path,x//2,y//2,cv2.imencode(".png",half)[1].tobytes())
    except Exception as e:
        print("image",cid,str(e),flush=True)

def main():
    DB.parent.mkdir(exist_ok=True)
    db=sqlite3.connect(DB)
    db.execute("pragma journal_mode=wal")
    db.execute("create table if not exists cards(id integer primary key,name text,hash text,url text,width integer,height integer,png blob)")
    old=dict(db.execute("select id,hash from cards"))
    known={int(line) for line in Path(__file__).with_name("card_ids.txt").read_text(encoding="ascii").splitlines() if line.strip()}
    items={}
    for number in [9,8,11,10,7,6,5,0,1,2,3,4]:
        try:
            data=json.loads(fetch("/web/CardSet/cardList?card_set_id="+str(10000+number)))["data"]
            for detail in data["card_details"].values():
                c=detail["common"]
                i=c["card_id"]
                if i in known and c.get("card_image_hash"):
                    items[i]=(i,re.sub("<[^>]+>","",c["name"]),c["card_image_hash"])
        except Exception as e:print(number,e,flush=True)
    work=sorted((r for r in items.values() if old.get(r[0])!=r[2]),key=lambda r:(r[0] not in (10931110,10834110,10931310),r[0]//10000%10!=3))
    print("work",len(work),"missing",known-items.keys(),flush=True)
    with ThreadPoolExecutor(6) as pool:
        for n,row in enumerate(pool.map(download,work)):
            if row:db.execute("insert or replace into cards values(?,?,?,?,?,?,?)",row)
            if n%10==2:
                db.commit()
                if n%100==2:print(n+1,flush=True)
    db.commit()
    stored = {row[0] for row in db.execute("select id from cards")}
    db.close()
    print("stored", len(stored), flush=True)
    if missing := known - stored:
        raise SystemExit(f"{len(missing)} images missing. Retry setup.ps1 -UpdateCatalog.")
if __name__=="__main__":main()
