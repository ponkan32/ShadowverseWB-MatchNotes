use super::*;
use std::collections::BTreeMap;
use std::io::Write;
fn csv_file(dir: &std::path::Path, name: &str, fields: &str, rows: Vec<Vec<String>>) -> R<()> {
    let mut f = fs::File::create(dir.join(name)).map_err(err)?;
    f.write_all(&[239, 187, 191]).map_err(err)?;
    let mut csv = csv::WriterBuilder::new()
        .terminator(csv::Terminator::CRLF)
        .from_writer(f);
    csv.write_record(fields.split(',')).map_err(err)?;
    for row in rows {
        csv.write_record(row.into_iter().map(|v| {
            if v.trim_start().starts_with(['=', '+', '-', '@']) {
                format!("'{v}")
            } else {
                v
            }
        }))
        .map_err(err)?;
    }
    csv.flush().map_err(err)
}
fn field(v: &Value, key: &str) -> String {
    match &v[key] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}
fn rate(a: usize, b: usize) -> String {
    if b == 0 {
        String::new()
    } else {
        format!("{:?}", (a as f64 / b as f64 * 1e6).round_ties_even() / 1e6)
    }
}
pub fn export(base: &std::path::Path) -> R<()> {
    let mut folders = fs::read_dir(base)
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    folders.sort_by_key(|f| f.file_name());
    let mut events = vec![];
    let mut games = BTreeMap::<String, usize>::new();
    let mut groups = BTreeMap::<[String; 3], [usize; 4]>::new();
    let mut seen = BTreeMap::new();
    for folder in folders {
        let id = folder.file_name().to_string_lossy().into_owned();
        let path = folder.path().join("notes.json");
        if !valid(&id) || !path.is_file() {
            continue;
        }
        let raw = fs::read_to_string(path).map_err(err)?;
        let note: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}')).map_err(err)?;
        let meta = |key| {
            let s = field(&note, key);
            let s = s.trim();
            if s.is_empty() {
                "不明".to_string()
            } else {
                s.to_owned()
            }
        };
        let (mine, opp, first, result) = (
            meta("mine"),
            meta("opponent"),
            meta("first"),
            meta("result"),
        );
        let invalid = || format!("{id}/notes.json の形式が不正です");
        let slot = ["勝利", "敗北", "引分", "不明"]
            .iter()
            .position(|s| *s == result)
            .ok_or_else(invalid)?;
        if !matches!(first.as_str(), "先攻" | "後攻" | "不明") {
            return Err(invalid());
        }
        *games.entry(opp.clone()).or_default() += 1;
        groups
            .entry([mine.clone(), opp.clone(), first.clone()])
            .or_default()[slot] += 1;
        let mut rows = note["events"].as_array().ok_or_else(invalid)?.clone();
        rows.sort_by_key(|v| v["ms"].as_u64());
        for e in rows {
            let ms = e["ms"].as_u64().ok_or_else(invalid)?;
            let number = |key: &str| e.get(key).map_or(Ok(0), |n| n.as_u64().ok_or_else(invalid));
            let card = number("card")?;
            let file = format!("{id}/frames/{ms:010}.jpg");
            let mut row = json!({"session":id,"mine":mine,"opponent":opp,"first":first,"result":result,"ms":ms,"turn":number("turn")?,"card":card,"image":if base.join(&file).is_file(){file}else{String::new()}});
            for key in ["side", "action", "name", "origin", "memo"] {
                if !e[key].is_null() && !e[key].is_string() {
                    return Err(invalid());
                }
                row[key] = json!(field(&e, key));
            }
            let origin = field(&row, "origin");
            let origin = origin.trim();
            row["origin"] = json!(if origin.is_empty() { "不明" } else { origin });
            let name = field(&row, "name").trim().to_owned();
            // Keep the original event even when it cannot identify a deck card.
            if row["side"] == "相手"
                && origin != "生成"
                && !(90_000_000..100_000_000).contains(&card)
                && (card > 0 || !matches!(name.as_str(), "" | "不明なカード"))
            {
                let key = (
                    opp.clone(),
                    card,
                    if card == 0 { name } else { String::new() },
                );
                seen.entry((key, id.clone()))
                    .or_insert_with(Vec::new)
                    .push(row.clone());
            }
            events.push(row);
        }
    }
    let out = base.join("reports");
    fs::create_dir_all(&out).map_err(err)?;
    let mut file = fs::File::create(out.join("events.jsonl")).map_err(err)?;
    for e in &events {
        writeln!(file, "{e}").map_err(err)?;
    }
    let fields =
        "session,mine,opponent,first,result,ms,turn,side,action,card,name,origin,memo,image";
    csv_file(
        &out,
        "events.csv",
        fields,
        events
            .iter()
            .map(|e| fields.split(',').map(|key| field(e, key)).collect())
            .collect(),
    )?;
    let mut matches = vec![];
    for ([mine, op, first], nums) in groups {
        let mut row = vec![mine, op, first, nums.iter().sum::<usize>().to_string()];
        row.extend(nums.iter().map(usize::to_string));
        row.push(rate(nums[0], nums[0] + nums[1]));
        matches.push(row)
    }
    csv_file(
        &out,
        "matchups.csv",
        "mine,opponent,first,games,wins,losses,draws,unknown,win_rate_decisive",
        matches,
    )?;
    let mut firsts = vec![];
    let mut total = BTreeMap::<_, (String, usize, usize, usize)>::new();
    for ((key, id), rows) in seen {
        let first = &rows[0];
        let used = rows.iter().find(|r| {
            matches!(
                r["action"].as_str(),
                Some("プレイ" | "結晶" | "進化" | "超進化" | "攻撃")
            )
        });
        let confirmed = usize::from(rows.iter().any(|r| r["origin"] == "デッキ"));
        let name = rows
            .iter()
            .map(|e| field(e, "name").trim().to_owned())
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        let mut row = vec![
            id,
            key.0.clone(),
            key.1.to_string(),
            name.clone(),
            confirmed.to_string(),
        ];
        row.extend(["ms", "turn", "image"].map(|k| field(first, k)));
        row.extend(
            ["ms", "turn", "action", "image"]
                .map(|k| used.map(|r| field(r, k)).unwrap_or_default()),
        );
        firsts.push(row);
        let t = total.entry(key).or_default();
        if !name.is_empty() {
            t.0 = name
        }
        t.1 += 1;
        t.2 += confirmed;
        t.3 += usize::from(used.is_some());
    }
    csv_file(
        &out,
        "opponent_first_use.csv",
        "session,opponent,card,name,deck_confirmed,first_seen_ms,first_seen_turn,first_seen_image,first_use_ms,first_use_turn,first_action,first_use_image",
        firsts,
    )?;
    let freq = total
        .into_iter()
        .map(|((op, card, _), (name, n, c, u))| {
            let g = games[&op];
            vec![
                op,
                card.to_string(),
                name,
                g.to_string(),
                n.to_string(),
                c.to_string(),
                u.to_string(),
                rate(n, g),
            ]
        })
        .collect();
    csv_file(
        &out,
        "opponent_cards.csv",
        "opponent,card,name,games,seen_games,confirmed_deck_games,used_games,seen_rate",
        freq,
    )
}
