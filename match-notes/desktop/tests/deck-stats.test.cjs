const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const deckStats = new Function(fs.readFileSync(path.join(__dirname,'../ui/deck-stats.js'),'utf8')+';return deckStats;')();
const e=(action, changes={})=>({card:1,name:'A',side:'自分',action,...changes});
const game=(result,...events)=>({note:{result,events}});
const draw=(...actions)=>deckStats([game('不明',...actions.map(a=>e(a)))],'自分')[0].draws;
test('opening, keep and final hand are one copy; same-name redraw is a new copy',()=>{
  assert.equal(draw('初手','キープ','交換後'),1);
  assert.equal(draw('キープ'),1);
  assert.equal(draw('初手','交換','交換後'),2);
  assert.equal(draw('初手','初手','交換','キープ','交換後','交換後','ドロー'),4);
  assert.equal(draw('初手','交換後'),1);
});
test('generated cards do not count as draws, but actual plays count',()=>{
  const g=game('勝利',e('ドロー',{origin:'生成'}),e('プレイ',{origin:'生成'}),e('ドロー',{card:90000001}),e('プレイ',{card:0,name:'不明なカード'}));
  const rows=deckStats([g],'自分'); assert.equal(rows.length,1);assert.equal(rows[0].draws,0);assert.equal(rows[0].uses,1);
});
test('count uses per event and wins/losses per game on the selected side only',()=>{
  const opp=e('プレイ',{side:'相手'});
  const games=[game('勝利',e('プレイ'),e('結晶'),e('プレイ'),e('攻撃')),game('敗北',e('プレイ'),opp,opp),game('引分',e('プレイ')),game('不明',e('結晶')),game('敗北',e('ドロー'))];
  const [self]=deckStats(games,'自分'), [other]=deckStats(games,'相手');
  assert.deepEqual([self.draws,self.uses,self.wins,self.losses],[1,6,1,1]);
  assert.deepEqual([other.uses,other.wins,other.losses],[2,0,1]);
});
