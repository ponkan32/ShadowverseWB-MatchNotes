// Aggregate from recorded events only. Each game has its own opening hand and result.
function deckStats(games, side) {
  const totals = new Map();
  for (const game of games) {
    const cards = new Map();
    for (const e of game.note.events) {
      if (e.side !== side) continue;
      const name = e.name?.trim(), id = e.card || name;
      if (!id || (!e.card && name === '不明なカード')) continue;
      const used = e.action === 'プレイ' || e.action === '結晶';
      const draw = side === '自分' && ['ドロー','初手','キープ','交換','交換後'].includes(e.action)
        && e.origin?.trim() !== '生成' && !(e.card >= 90000000 && e.card < 100000000);
      if (!used && !draw) continue;
      if (!cards.has(id)) cards.set(id, {name, uses:0, ドロー:0, 初手:0, キープ:0, 交換:0, 交換後:0, rows:[]});
      const entry = cards.get(id);
      if (used) entry.uses++; else entry[e.action]++;
      entry.rows.push([game,e]);
    }
    for (const [id,c] of cards) {
      if (!totals.has(id)) totals.set(id,{name:c.name, draws:0, uses:0, wins:0, losses:0, rows:[]});
      const t = totals.get(id);
      // Three snapshots of the same hand: initial, decisions, final. Without a
      // decision, count only provably new copies, not a speculative redraw.
      const initial = Math.max(c.初手, c.交換 + c.キープ);
      t.draws += initial + Math.max(0, c.交換後 - (initial - c.交換)) + c.ドロー;
      t.uses += c.uses;
      if (c.uses && game.note.result === '勝利') t.wins++;
      if (c.uses && game.note.result === '敗北') t.losses++;
      for (const row of c.rows) t.rows.push(row);
    }
  }
  return [...totals.values()].sort((a,b) => b.uses-a.uses || b.draws-a.draws || (a.name||'').localeCompare(b.name||'','ja'));
}
