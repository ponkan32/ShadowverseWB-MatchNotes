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
 });mode()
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
let prefs, color, active, pollHandle, busy=false;
function help() {
 text("modeHelp",$("background").checked?
  "オン：記録を始めるとこの画面が閉じます。もう一度アプリを開くと停止できます。":
  "オフ：記録中も画面を開き、自分と相手の行動をリアルタイムで表示します。")
}
function pick(value){
 color=value;
 document.querySelectorAll("[data-color]").forEach(b=>b.setAttribute("aria-pressed",String(b.dataset.color===color)))
}
function mode(){
 text("confirmHelp",prefs.background?
   "記録が始まると画面が閉じます。停止するときはアプリをもう一度開いてください。":
   "自分と相手の行動をこの画面に表示します。終了時は「記録停止」を押してください。");
 message(prefs.background?"バックグラウンド記録 · 停止時はアプリをもう一度開いてください。":"リアルタイム表示 · 記録中もログを確認できます。")
}
$("settings").onclick=()=>{$("background").checked=prefs.background;help();pick(prefs.frame);$("prefs").showModal()};
$("background").onchange=help;
document.querySelectorAll("[data-color]").forEach(b=>b.onclick=()=>pick(b.dataset.color));
$("prefClose").onclick=()=>$("prefs").close();
$("prefSave").onclick=act(async()=>{
 const next={background:$("background").checked,frame:color};
 await invoke("set_settings",next);prefs=next;$("prefs").close();mode()
});
function displayLive(state){
 active=state.id;
 document.querySelector("main").hidden=true;
 $("live").hidden=false;
 for(const k of ["settings","stats","history","export"])$(k).hidden=true;
 $("start").classList.add("stop");text("start","■　記録停止");
 text("timer",elapsed(state.ms));
 const lines=$("lines");
 for(const e of state.events.slice(lines.children.length)){
   const row=node("tr","");
   const name=node("td",e.name||e.memo||"—");
   if(e.name&&e.memo)name.append(node("small",e.memo));
   row.append(node("td",elapsed(e.ms)),node("td",e.side==="不明"?"—":e.side,e.side==="相手"?"opp":e.side==="自分"?"me":""),node("td",e.action),name);
   lines.append(row);
   if($("follow").checked)$("feed").scrollTop=$("feed").scrollHeight
 }
 for(const [id,side] of [["meTotal","自分"],["oppTotal","相手"]]){
   text(id,state.events.filter(e=>e.side===side&&e.action==="プレイ").length)
 }
 text("evTotal",state.events.length)
}
$("follow").onchange=()=>{if($("follow").checked)$("feed").scrollTop=$("feed").scrollHeight};
async function update(){
 if(busy)return;
 try{
   const state=await invoke("live_status");
   if(busy)return;
   if(!state||active!==state.id){location.reload();return}
   displayLive(state)
 }catch(e){text("liveStatus","ログを再確認しています。"+e)}
 if(!busy)pollHandle=setTimeout(update,400)
}
function follow(state){
 $("lines").replaceChildren();displayLive(state);pollHandle=setTimeout(update,400)
}
$("start").onclick=act(async()=>{
 if(!active){$("confirm").showModal();return}
 busy=true;clearTimeout(pollHandle);$("start").disabled=true;text("start","保存中…");
 try{await invoke("stop_live",{id:active});location.reload()}
 catch(e){busy=false;$("start").disabled=false;text("start","■　記録停止");text("liveStatus",String(e));await update()}
});
$("no").onclick=()=>$("confirm").close();
$("yes").onclick=act(async()=>{
 $("confirm").close();await save();$("start").disabled=true;$("settings").disabled=true;message("ゲームに接続中…");
 try{
   await invoke("record");
   if(!prefs.background){
     const state=await invoke("live_status");
     if(!state)throw Error("ゲーム画面を確認できません。最小化を解除してください。");
     follow(state)
   }
 }finally{$("start").disabled=false;$("settings").disabled=false}
});
act(async()=>{
 prefs=await invoke("settings");
 const state=await invoke("live_status");
 if(state){follow(state);return}
 const data=await invoke("library");notes=data.notes;cards=data.cards;
 $("catalog").replaceChildren(...cards.map(([id,n])=>new Option(n,n+" · "+id)));
 select(notes[0]);mode();
 if(data.test && !notes.length){
   const target=await invoke("test_mode");
   if(target==="settings"){$("settings").click();return}
   if(target==="live" || target==="cycle"){
    $("settings").click();$("background").click();await $("prefSave").onclick();
   }
   $("start").click();
   await new Promise(r=>setTimeout(r,1200));await $("yes").onclick();
   if(target==="cycle" && active)setTimeout(()=>$("start").click(),2400)
 }
})();
