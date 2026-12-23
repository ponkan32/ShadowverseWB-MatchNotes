const $=id=>document.getElementById(id),invoke=window.__TAURI__.core.invoke;
let notes,cards,current,draft,editing,dirty=false;
const text=(id,s)=>$(id).textContent=s, message=s=>text("status",s);
const act=(fn)=>async()=>{try{await fn()}catch(e){message(String(e));if($("edit").open)alert(String(e))}};
function node(tag,s,cls=""){const n=document.createElement(tag);n.textContent=s;n.className=cls;return n}
function choices(id,values){$(id).replaceChildren(...values.map(v=>new Option(v,v)))}
choices("first",["不明","先攻","後攻"]);choices("result",["不明","勝利","敗北","引分"]);
choices("side",["相手","自分","不明"]);choices("origin",["不明","デッキ","生成"]);
choices("action",["プレイ","進化","超進化","攻撃","公開","ターン終了","マリガン","その他","画面表示","ログ"]);
const meta=["mine","opponent","first","result"];
const date=id=>id.slice(0,4)+"/"+id.slice(4,6)+"/"+id.slice(6,8)+"　"+id.slice(9,11)+":"+id.slice(11,13);
const elapsed=t=>[Math.floor(t/60000),Math.floor(t/1000)%60].map(n=>String(n).padStart(2,"0")).join(":");
const deck=v=>v?.trim()||"不明";
function list(){
 text("size",notes.length+" 戦");$("list").replaceChildren();
 for(const g of notes){
 const n=g.note,title=deck(n.mine)+" vs "+deck(n.opponent);
 if(!(g.id+date(g.id)+title).includes($("find").value.trim()))continue;
 const b=node("button",title,g===current?"chosen":"");b.prepend(node("small",date(g.id)+"　"+n.result));
 b.onclick=act(async()=>{await save();select(g)});$("list").append(b)
 }}
function select(g){
 current=g;dirty=false;list();
 $("history").classList.add("on");$("stats").classList.remove("on");$("research").hidden=true;
 $("empty").hidden=!!g;$("detail").hidden=$("save").hidden=!g;
 if(!g){message("画像・動画は保存しません");return}
 draft=structuredClone(g.note);text("title",date(g.id));
 for(const k of meta)$(k).value=draft[k]??"";
 text("amount",draft.events.length+" 件");$("rows").replaceChildren();
 draft.events.forEach((e,i)=>{
 const tr=node("tr","");tr.onclick=()=>edit(i);
 const name=node("td",e.name||"");if(e.memo)name.append(node("small",e.memo));
 const b=node("button","編集");
 tr.append(node("td",elapsed(e.ms)),node("td",e.turn||"—"),node("td",e.side,e.side==="自分"?"me":e.side==="相手"?"opp":""),node("td",e.action),name,node("td",""));tr.lastChild.append(b);$("rows").append(tr)
 });message("ログ開始後は、このアプリを再起動すると記録を停止できます。")
}
async function save(){
 if(!current||!dirty)return;
 for(const k of meta)draft[k]=$(k).value;
 await invoke("save",{id:current.id,previous:current.note,note:draft});
 current.note=structuredClone(draft);dirty=false;list();message("保存しました")
}
for(const k of meta)$(k).oninput=()=>{dirty=true;message("未保存の変更があります")};
window.onbeforeunload=e=>{if(dirty){e.preventDefault();e.returnValue=true}};
const fields=["ms","turn","side","action","origin","memo"];
function edit(i){
 editing=i;const e=draft.events[i]||{ms:draft.events.at(-1)?.ms||0,turn:0,side:"相手",action:"プレイ",origin:"不明",memo:""};
 for(const k of fields)$(k).value=e[k]??"";
 $("card").value=e.card?e.name+" · "+e.card:e.name||"";$("remove").hidden=i<0;$("edit").showModal()
}
$("apply").onclick=act(async()=>{
 const e={...draft.events[editing]};
 for(const k of fields)e[k]=$(k).value;
 for(const k of ["ms","turn"]){e[k]=Number(e[k]);if(!Number.isSafeInteger(e[k])||e[k]<0)throw Error("時刻とターンには整数を入力してください")}
 const input=$("card").value.trim();
 const found=cards.filter(([id,n])=>input===String(id)||input===n||input===n+" · "+id);
 if(input&&found.length!==1)throw Error("候補からカードを選択してください");
 [e.card,e.name]=found[0]||[0,""];
 const before=draft.events.slice();if(editing<0)draft.events.push(e);else draft.events[editing]=e;
 draft.events.sort((a,b)=>a.ms-b.ms);dirty=true;
 try{await save()}catch(error){draft.events=before;throw error}
 $("edit").close();select(current)
});
$("remove").onclick=act(async()=>{if(confirm("この行を削除しますか？")){const [e]=draft.events.splice(editing,1);dirty=true;try{await save()}catch(error){draft.events.splice(editing,0,e);throw error}$("edit").close();select(current)}});
$("cancel").onclick=()=>$("edit").close();$("add").onclick=()=>edit(-1);
$("save").onclick=act(save);$("find").oninput=list;
$("history").onclick=act(async()=>{await save();select(current)});
$("stats").onclick=act(async()=>{
 await save();$("detail").hidden=$("save").hidden=$("empty").hidden=true;$("research").hidden=false;
 $("stats").classList.add("on");$("history").classList.remove("on");text("title","デッキ分析");
 for(const [k,v] of [["myfilter","mine"],["oppfilter","opponent"],["order","first"]])choices(k,["すべて",...new Set(notes.map(g=>deck(g.note[v])))]);
 stats()
});
function stats(){
 const games=notes.filter(({note:n})=>[["myfilter","mine"],["oppfilter","opponent"],["order","first"]].every(([k,v])=>$(k).value==="すべて"||$(k).value===deck(n[v])));
 const count=s=>games.filter(g=>g.note.result===s).length,w=count("勝利"),l=count("敗北");
 text("summary",games.length+" 戦　 "+w+" 勝　 "+l+" 敗　 勝率 "+(w+l?(100*w/(w+l)).toFixed(1)+"%":"—"));
 const data=new Map();
 for(const g of games)for(const e of g.note.events){
 if(e.side!=="相手"||e.origin==="生成"||!e.card)continue;
 if(!data.has(e.card))data.set(e.card,{name:e.name,seen:new Set(),deck:new Set(),first:Infinity,rows:[]});
 const c=data.get(e.card);c.seen.add(g);c.rows.push([g,e]);if(e.origin==="デッキ")c.deck.add(g);
 if(e.turn&&["プレイ","攻撃","進化","超進化"].includes(e.action))c.first=Math.min(c.first,e.turn)
 }
 $("freq").replaceChildren();for(const c of [...data.values()].sort((a,b)=>b.seen.size-a.seen.size)){
 const tr=node("tr","");for(const s of [c.name,(100*c.seen.size/games.length).toFixed(1)+"%",c.seen.size+"/"+games.length,c.deck.size,isFinite(c.first)?"T"+c.first:"—"])tr.append(node("td",s));
 tr.onclick=()=>{text("ename",c.name);$("sources").replaceChildren();for(const [g,e] of c.rows){const b=node("button",date(g.id)+"　"+elapsed(e.ms)+"　"+e.action+"　"+e.origin);b.onclick=()=>{$("evidence").close();select(g)};$("sources").append(b)}$("evidence").showModal()};$("freq").append(tr)
 }
 message("勝率は勝敗が確定した試合だけで計算します。")
}
for(const id of ["myfilter","oppfilter","order"])$(id).onchange=stats;
$("back").onclick=()=>$("evidence").close();
$("folder").onclick=act(()=>invoke("folder",{export:false}));
$("export").onclick=act(async()=>{await save();await invoke("folder",{export:true});message("CSV・JSONL を出力しました")});
$("start").onclick=()=> $("confirm").showModal();$("no").onclick=()=>$("confirm").close();
$("yes").onclick=act(async()=>{$("confirm").close();await save();$("start").disabled=true;message("ゲームに接続中…");try{await invoke("record")}finally{$("start").disabled=false}});
act(async()=>{
 const data=await invoke("library");notes=data.notes;cards=data.cards;
 $("catalog").replaceChildren(...cards.map(([id,n])=>new Option(n,n+" · "+id)));
 select(notes[0]);
 if(data.test){
   if(current?.id==="20000101-000000-000"){
     $("mine").value="検証デッキ";dirty=true;
     await save();edit(-1);$("card").value="10021310";$("turn").value=3;$("apply").click();
     await new Promise(r=>setTimeout(r,500));
     if($("edit").open)throw Error("編集テスト失敗");
     await invoke("folder",{export:true});$("stats").click();await new Promise(r=>setTimeout(r,350));
     if(!document.querySelector("#freq tr"))throw Error("集計テスト失敗");select(current);
     await new Promise(r=>setTimeout(r,5500));
   }
   $("start").click();setTimeout(()=>$("yes").click(),1500)
 }
})();
