const $=id=>document.getElementById(id),invoke=window.__TAURI__.core.invoke;
let notes,cards,current,draft,editing,dirty=false;
const text=(id,s)=>$(id).textContent=s, message=s=>text("status",s);
const act=(fn)=>async()=>{try{await fn()}catch(e){message(String(e));if($("edit").open)alert(String(e))}};
function node(tag,s,cls=""){const n=document.createElement(tag);n.textContent=s;n.className=cls;return n}
function choices(id,values){$(id).replaceChildren(...values.map(v=>new Option(v,v)))}
choices("first",["不明","先攻","後攻"]);choices("result",["不明","勝利","敗北","引分"]);
const sideLabel=side=>!side||side==="不明"?"-":side;
$("side").replaceChildren(...["相手","自分","不明"].map(side=>new Option(sideLabel(side),side)));
const origins={"不明":"-","デッキ":"ドロー","生成":"トークン"};
$("origin").replaceChildren(...Object.entries(origins).map(([value,label])=>new Option(label,value)));
choices("action",["プレイ","結晶","進化","超進化","攻撃","公開","ドロー","ターン開始","ターン終了","マリガン","初手","交換","キープ","交換後","その他","画面表示","ログ"]);
const meta=["mine","opponent","first","result"];
const date=id=>id.slice(0,4)+"/"+id.slice(4,6)+"/"+id.slice(6,8)+"　"+id.slice(9,11)+":"+id.slice(11,13);
const elapsed=t=>Math.floor(t/1000)+"秒";
const deck=v=>v?.trim()||"不明";
function logCount(events){
 const decisions=events.filter(e=>e.side==="自分"&&["交換","キープ"].includes(e.action));
 const summary=decisions.length===4?"　"+decisions.filter(e=>e.action==="交換").length+"枚交換":"";
 return events.length+" 件"+summary
}
function list(){
 renderScore();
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
 text("amount",logCount(draft.events));$("rows").replaceChildren();
 draft.events.forEach((e,i)=>{
 const tr=node("tr","");tr.onclick=()=>edit(i);
 const name=node("td",e.name||"—");
 const b=node("button",unresolved(e)?"カードを指定":"編集");
 tr.append(node("td",elapsed(e.ms)),node("td",e.turn||"—"),node("td",sideLabel(e.side),e.side==="自分"?"me":e.side==="相手"?"opp":""),node("td",e.action),name,node("td",""));tr.lastChild.append(b);$("rows").append(tr)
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
const fields=["turn","side","action","origin"];
const isToken=id=>id>=90000000&&id<100000000;
const unresolved=e=>!e.card&&e.name?.trim()==="不明なカード";
function showWarnings(warnings){
 $("warnings").hidden=!warnings.length;
 text("warningCount",warnings.length+" 件の記録に関するお知らせ");
 $("warnings").open=warnings.length>0;
 $("warningList").replaceChildren(...warnings.map(w=>node("li",w)))
}

function cardChoices(rows){
 const counts=new Map(),seen=new Map();
 for(const [,name] of rows)counts.set(name,(counts.get(name)||0)+1);
 return rows.map(([id,name])=>{
  const index=(seen.get(name)||0)+1;
  seen.set(name,index);
  return [id,name,counts.get(name)>1?name+"（"+index+"）":name]
 })
}
function edit(i){
 editing=i;const e=draft.events[i]||{ms:draft.events.at(-1)?.ms||0,turn:0,side:"相手",action:"プレイ",origin:"不明"};
 for(const k of fields)$(k).value=e[k]??"";
 if(!$("side").value)$("side").value="不明";
 $("seconds").value=Math.floor(e.ms/1000);
 $("origin").value=isToken(e.card)?"生成":e.origin||"不明";
 $("card").value=cards.find(([id])=>id===e.card)?.[2]||e.name||"";
 $("cardHelp").hidden=!unresolved(e);
 $("remove").hidden=i<0;$("edit").showModal();
 if(unresolved(e))$("card").select()
}
$("apply").onclick=act(async()=>{
 const e={...draft.events[editing]};
 for(const k of fields)e[k]=$(k).value;
 const seconds=$("seconds").valueAsNumber;
 e.turn=$("turn").valueAsNumber;
 if(!Number.isSafeInteger(seconds)||!Number.isSafeInteger(seconds*1000)||seconds<0||!Number.isSafeInteger(e.turn)||e.turn<0)
  throw Error("経過秒とターンには0以上の整数を入力してください");
 if(Math.floor(e.ms/1000)!==seconds)e.ms=seconds*1000;
 const input=$("card").value.trim();
 const found=cards.find(([, ,label])=>input===label);
 if(input&&!found&&input!==e.name)throw Error("候補からカードを選択してください");
 if(found||!input)[e.card,e.name]=found||[0,""];
 if(isToken(e.card))e.origin="生成";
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
let statsSide="相手";
for(const [id,side] of [["ownStats","自分"],["oppStats","相手"]])$(id).onclick=()=>{statsSide=side;stats()};
function stats(){
 const games=notes.filter(({note:n})=>[["myfilter","mine"],["oppfilter","opponent"],["order","first"]].every(([k,v])=>$(k).value==="すべて"||$(k).value===deck(n[v])));
 const count=s=>games.filter(g=>g.note.result===s).length,w=count("勝利"),l=count("敗北");
 text("summary",games.length+" 戦　 "+w+" 勝　 "+l+" 敗　 勝率 "+(w+l?(100*w/(w+l)).toFixed(1)+"%":"—"));
 const own=statsSide==="自分";
 for(const [id,on] of [["ownStats",own],["oppStats",!own]]){$(id).setAttribute("aria-pressed",String(on));$(id).classList.toggle("primary",on)}
 const headers=own?["カード名","引いた回数","使用した回数","使用した際の勝率"]:["カード名","使われた数","使われて負けた試合","使用された際の勝率"];
 $("statsHead").replaceChildren(...headers.map(s=>node("th",s)));
 text("statsHelp",own?"引いた回数は記録で確認できた分のみです。キープは1枚として数え、生成カードは含めません。使用はプレイ・結晶が対象です。":"プレイ・結晶は1回ごとに数えます。勝率はそのカードを使われたときの自分の勝率です。同じ試合で何回使われても勝敗は1回だけ数えます。");
 $("freq").replaceChildren();for(const c of deckStats(games,statsSide)){
  const decided=c.wins+c.losses;
  const rate=decided?(100*c.wins/decided).toFixed(1)+"%（"+c.wins+"勝"+c.losses+"敗）":"—";
  const tr=node("tr","");for(const s of (own?[c.name,c.draws,c.uses,rate]:[c.name,c.uses,c.losses,rate]))tr.append(node("td",s));
  tr.onclick=()=>{text("ename",c.name);$("sources").replaceChildren();for(const [g,e] of c.rows){const b=node("button",date(g.id)+"　"+elapsed(e.ms)+"　"+e.action+"　"+(origins[e.origin]||"-"));b.onclick=()=>{$("evidence").close();select(g)};$("sources").append(b)}$("evidence").showModal()};$("freq").append(tr)
 }
 if(!$("freq").children.length){const row=node("tr",""),cell=node("td","この条件に該当するカードの記録はありません。");cell.colSpan=headers.length;row.append(cell);$("freq").append(row)}
 message("勝率は勝敗が確定した試合だけで計算します。")
}
for(const id of ["myfilter","oppfilter","order"])$(id).onchange=stats;
$("back").onclick=()=>$("evidence").close();
$("folder").onclick=act(()=>invoke("folder"));
let prefs, color, active, pollHandle, busy=false;
const scoreKey="match-session";
function sessionScore(games,after){
 let wins=0,losses=0,draws=0;
 for(const {id,note} of games){
  if(id<=after)continue;
  if(note.result==="勝利")wins++;
  if(note.result==="敗北")losses++;
  if(note.result==="引分")draws++;
 }
 const rate=wins+losses?(100*wins/(wins+losses)).toFixed(1)+"%":"-";
 return wins+"勝 "+losses+"敗"+(draws?" "+draws+"分":"")+"　勝率 "+rate
}
function renderScore(){
 const session=JSON.parse(sessionStorage.getItem(scoreKey));
 if(!session)return;
 if(notes){
  session.label=sessionScore(notes,session.after);
  sessionStorage.setItem(scoreKey,JSON.stringify(session));
  localStorage.setItem(scoreKey,JSON.stringify(session))
 }
 $("score").hidden=!prefs.score;
 text("score",session.label)
}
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
$("settings").onclick=()=>{$("showScore").checked=prefs.score;$("background").checked=prefs.background;help();pick(prefs.frame);$("prefs").showModal()};
$("background").onchange=help;
document.querySelectorAll("[data-color]").forEach(b=>b.onclick=()=>pick(b.dataset.color));
$("prefClose").onclick=()=>$("prefs").close();
$("prefSave").onclick=act(async()=>{
 const next={score:$("showScore").checked,background:$("background").checked,frame:color};
 await invoke("set_settings",next);prefs=next;renderScore();$("prefs").close();mode()
});
function displayLive(state){
 active=state.id;
 document.querySelector("main").hidden=true;
 $("live").hidden=false;
 for(const k of ["settings","stats","history"])$(k).hidden=true;
 $("start").classList.add("stop");text("start","■　記録停止");
 text("timer",elapsed(state.ms));
 const turn=state.events.findLast(e=>e.action==="ターン開始"&&e.turn);
 text("currentTurn",turn?sideLabel(turn.side)+" "+turn.turn+"ターン目":"ターン -");
 const lines=$("lines");
 for(let i=0;i<lines.children.length && i<state.events.length;i++){
   const cell=lines.children[i].cells[3];
   if(cell.textContent!==state.events[i].action)cell.textContent=state.events[i].action
 }
 for(const e of state.events.slice(lines.children.length)){
   const row=node("tr","");
   const name=node("td",e.name||"—");

   row.append(node("td",elapsed(e.ms)),node("td",e.turn||"—"),node("td",sideLabel(e.side),e.side==="相手"?"opp":e.side==="自分"?"me":""),node("td",e.action),name);
   lines.append(row);
   if($("follow").checked)$("feed").scrollTop=$("feed").scrollHeight
 }
 for(const [id,side] of [["meTotal","自分"],["oppTotal","相手"]]){
   text(id,state.events.filter(e=>e.side===side&&["プレイ","結晶"].includes(e.action)).length)
 }
 text("evTotal",logCount(state.events))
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
 if(prefs.resumed && !sessionStorage.getItem(scoreKey) && localStorage.getItem(scoreKey))
  sessionStorage.setItem(scoreKey,localStorage.getItem(scoreKey));
 renderScore();
 const state=await invoke("live_status");
 if(state){follow(state);return}
 const data=await invoke("library");notes=data.notes;cards=cardChoices(data.cards);showWarnings(data.warnings);
 if(!sessionStorage.getItem(scoreKey))
  sessionStorage.setItem(scoreKey,JSON.stringify({after:notes[0]?.id||""}));
 $("catalog").replaceChildren(...cards.map(([, ,label])=>new Option(label,label)));
 select(notes[0]);mode();
 if(data.test && notes[0]?.note.events.length && await invoke("test_mode")==="edit")edit(0);
 if(data.test && !notes.length && !data.warnings.length){
   const target=await invoke("test_mode");
   if(target==="settings"){$("settings").click();return}
   if(target==="background"){
    $("settings").click();$("background").click();await $("prefSave").onclick();
   }
   $("start").click();
   await new Promise(r=>setTimeout(r,1200));await $("yes").onclick();
   if(target==="cycle" && active)setTimeout(()=>$("start").click(),2400)
 }
})();
