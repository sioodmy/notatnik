use super::*;
use std::{fs, net::TcpListener};
use tempfile::tempdir;

fn run(e: &mut Engine, cmd: Value) -> Value {
    e.execute(cmd).unwrap()
}
fn snapshot(e: &mut Engine) -> Value {
    run(e, json!({"op":"snapshot"}))
}
fn first(e: &mut Engine) -> Value {
    snapshot(e)["books"][0]["id"].clone()
}
fn add(e: &mut Engine, book: &Value, text: &str) -> Value {
    let result = run(
        e,
        json!({"op":"saveNote","bookId":book,"title":"Test","body":text,"emoji":"🌿","media":[]}),
    );
    result["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == result["createdId"])
        .unwrap()
        .clone()
}
fn update(n: &Value, body: &str) -> Value {
    let mut cmd = n.clone();
    cmd["op"] = json!("saveNote");
    cmd["body"] = json!(body);
    cmd
}
fn listen(e: &mut Engine, book: &Value) {
    let addr = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    run(e, json!({"op":"connect","bookId":book,"address":addr}));
}
fn invite(e: &mut Engine, book: &Value, ro: bool) -> Value {
    run(e, json!({"op":"invite","bookId":book,"readOnly":ro}))["invitation"]["code"].clone()
}

#[test]
fn deleting_a_notebook_requires_its_exact_name_and_only_removes_the_local_copy() -> Result<()> {
    let owner_dir = tempdir()?;
    let peer_dir = tempdir()?;
    let mut owner = Engine::open(owner_dir.path())?;
    let mut peer = Engine::open(peer_dir.path())?;
    let book = first(&mut owner);
    add(&mut owner, &book, "Public note");
    let private = add(&mut owner, &book, "Private note");
    let unlock = json!({"op":"unlock","bookId":book,"password":"book deletion test"});
    run(&mut owner, unlock.clone());
    run(
        &mut owner,
        json!({"op":"protect","id":private["id"],"revision":private["revision"],"hidden":true}),
    );
    run(
        &mut owner,
        json!({"op":"captureQuickNote","bookId":book,"text":"Inbox item"}),
    );
    listen(&mut owner, &book);
    let code = invite(&mut owner, &book, true);
    let joined = run(&mut peer, json!({"op":"join","invite":code}));
    let peer_book = &joined["createdId"];
    assert!(
        joined["books"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| { b["id"] == *peer_book && b["readOnly"] == true })
    );

    for wrong in ["", "osobiste", "Osobiste "] {
        assert!(
            owner
                .execute(json!({"op":"deleteBook","bookId":book,"confirmation":wrong}))
                .is_err()
        );
    }
    assert_eq!(snapshot(&mut owner)["quickBook"], book);
    assert_eq!(
        run(&mut owner, unlock)["notes"].as_array().unwrap().len(),
        3
    );
    assert!(!owner.keys.is_empty());

    let deleted = run(
        &mut owner,
        json!({"op":"deleteBook","bookId":book,"confirmation":"Osobiste"}),
    );
    assert_eq!(deleted["books"], json!([]));
    assert_eq!(deleted["notes"], json!([]));
    assert!(deleted["quickBook"].is_null());
    assert!(owner.keys.is_empty());
    assert!(owner.listeners.is_empty());
    drop(owner);
    assert_eq!(
        snapshot(&mut Engine::open(owner_dir.path())?)["books"],
        json!([])
    );

    let peer_copy = snapshot(&mut peer);
    assert!(
        peer_copy["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|note| { note["bookId"] == *peer_book && note["body"] == "Public note" })
    );
    let removed = run(
        &mut peer,
        json!({"op":"deleteBook","bookId":peer_book,"confirmation":"Osobiste"}),
    );
    assert_eq!(removed["books"].as_array().unwrap().len(), 1);
    Ok(())
}

#[test]
fn dense_search_keeps_the_best_matches_and_their_source_lines() -> Result<()> {
    let dir = tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let book = first(&mut engine);
    let common = "Długi wiersz z hasłem";
    let body = format!(
        "{}\r\n!{{clip}}\r\n!{{clip}}\r\n",
        vec![common; 2_500].join("\r\n")
    );
    let first = run(
        &mut engine,
        json!({
            "op":"saveNote", "bookId":book, "title":"Zapis", "body":body, "emoji":"",
            "media":[{"id":"clip", "kind":"transcript", "title":"Nagrane", "transcript":"Słowo niezwykłe", "files":[]}]
        }),
    );
    let best = add(&mut engine, &book, "haslem na początku");
    let hits = run(&mut engine, json!({"op":"search","query":"haslem"}));
    let hits = hits.as_array().unwrap();
    assert_eq!(hits.len(), 200);
    assert_eq!(hits[0]["id"], best["id"]);
    for (index, hit) in hits[1..].iter().enumerate() {
        assert_eq!(hit["id"], first["createdId"]);
        assert_eq!(hit["line"], index + 1);
        assert_eq!(hit["text"], common);
    }
    let audio = run(&mut engine, json!({"op":"search","query":"niezwykłe"}));
    assert_eq!(audio[0]["line"], 2501);
    Ok(())
}

#[test]
fn legacy_subnote_creation_cannot_save_a_dangling_link() -> Result<()> {
    let dir = tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let book = first(&mut engine);
    let id = Id::new_v4();
    let result = engine.execute(json!({
        "op": "saveNote", "bookId": book, "title": "Plan", "emoji": "", "media": [],
        "body": format!("@^<subnote|{id}|0||Rozdział>"),
        "subnote": {"id": id, "title": "Rozdział"}
    }));
    assert!(result.is_err());
    assert!(
        snapshot(&mut engine)["notes"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    Ok(())
}

#[test]
fn theme_variants_round_trip_through_settings_and_storage() -> Result<()> {
    let dir = tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let mut ids = HashSet::new();
    for family in themes::catalog() {
        for (variant, dark) in [(&family.light, false), (&family.dark, true)] {
            assert!(ids.insert(variant.id), "duplicate theme ID: {}", variant.id);
            assert_eq!(themes::find(variant.id).unwrap().2, dark);
            let mut command = snapshot(&mut engine)["settings"].clone();
            command["op"] = json!("settings");
            command["theme"] = json!(variant.id);
            assert_eq!(engine.execute(command)?["settings"]["theme"], variant.id);
            drop(engine);
            engine = Engine::open(dir.path())?;
            assert_eq!(snapshot(&mut engine)["settings"]["theme"], variant.id);
        }
    }
    for legacy in ["light", "dark", "rose", "violet"] {
        assert!(ids.contains(legacy), "missing existing theme: {legacy}");
    }
    let saved = snapshot(&mut engine)["settings"].clone();
    let mut invalid = saved.clone();
    invalid["op"] = json!("settings");
    invalid["theme"] = json!("unknown-theme");
    assert!(engine.execute(invalid).is_err());
    assert_eq!(snapshot(&mut engine)["settings"], saved);
    Ok(())
}

#[test]
fn persistence_order_and_stale_writes() -> Result<()> {
    let dir = tempdir()?;
    let mut e = Engine::open(dir.path())?;
    assert!(Engine::open(dir.path()).is_err());
    let book = first(&mut e);
    let a = add(&mut e, &book, "Pierwsza");
    let b = add(&mut e, &book, "Druga");
    run(&mut e, json!({"op":"move","id":b["id"],"direction":-1}));
    assert_eq!(snapshot(&mut e)["notes"][0]["id"], b["id"]);
    run(&mut e, update(&a, "NOWY TEKST"));
    assert!(e.execute(update(&a, "stara wersja")).is_err());
    let other = run(
        &mut e,
        json!({"op":"createBook","name":"Biblioteka","color":"#a6aa10"}),
    );
    let mut cmd = update(&b, "Nie przenoś");
    cmd["bookId"] = other["createdId"].clone();
    assert!(e.execute(cmd).is_err());
    drop(e);
    let mut data = fs::read(dir.path().join("library.v1"))?;
    assert!(!String::from_utf8_lossy(&data).contains("NOWY TEKST"));
    let mut e = Engine::open(dir.path())?;
    assert_eq!(snapshot(&mut e)["notes"][1]["body"], "NOWY TEKST");
    drop(e);
    data[25] ^= 1;
    fs::write(dir.path().join("library.v1"), &data)?;
    assert!(Engine::open(dir.path()).is_err());
    assert_eq!(fs::read(dir.path().join("library.v1"))?, data);
    Ok(())
}

#[test]
fn swap_notes_persists_without_moving_intervening_notes() -> Result<()> {
    let dir = tempdir()?;
    let mut e = Engine::open(dir.path())?;
    let book = first(&mut e);
    let a = add(&mut e, &book, "a");
    let b = add(&mut e, &book, "b");
    let c = add(&mut e, &book, "c");
    let other_book = run(
        &mut e,
        json!({"op":"createBook","name":"Inny","color":"#5b83cd"}),
    )["createdId"]
        .clone();
    let other_note = add(&mut e, &other_book, "other");

    run(
        &mut e,
        json!({"op":"swapNotes","id":a["id"],"targetId":c["id"]}),
    );
    assert!(
        e.execute(json!({"op":"swapNotes","id":a["id"],"targetId":other_note["id"]}))
            .is_err()
    );
    drop(e);

    let mut e = Engine::open(dir.path())?;
    let state = snapshot(&mut e);
    assert_eq!(&state["notes"].as_array().unwrap()[..3], &[c, b, a]);
    Ok(())
}

#[test]
fn pin_keypad_hint_is_learned_locally_after_a_successful_unlock() -> Result<()> {
    let dir = tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let book = first(&mut engine);
    let pin = "0392617";
    let unlock =
        |book: &Value, password: &str| json!({"op":"unlock","bookId":book,"password":password});
    let created = run(&mut engine, unlock(&book, pin));
    assert_eq!(created["books"][0]["pinLength"], 7);
    let backup = run(&mut engine, json!({"op":"export"}))["json"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(!backup.contains("pin_length"));

    let imported_dir = tempdir()?;
    let mut imported = Engine::open(imported_dir.path())?;
    let state = run(&mut imported, json!({"op":"import","json":backup}));
    let book = state["books"][1]["id"].clone();
    assert!(state["books"][1]["pinLength"].is_null());
    assert!(imported.execute(unlock(&book, "111111")).is_err());
    assert!(snapshot(&mut imported)["books"][1]["pinLength"].is_null());
    assert_eq!(
        run(&mut imported, unlock(&book, pin))["books"][1]["pinLength"],
        7
    );

    drop(imported);
    let mut imported = Engine::open(imported_dir.path())?;
    let state = snapshot(&mut imported);
    assert_eq!(state["books"][1]["pinLength"], 7);
    assert_eq!(state["books"][1]["unlocked"], false);
    Ok(())
}

#[test]
fn vault_never_exports_plaintext_and_locks_index() -> Result<()> {
    let dir = tempdir()?;
    let mut e = Engine::open(dir.path())?;
    let book = first(&mut e);
    let content = "Tekst prywatny @{2028-02-19}";
    let media = json!([{"id":"foto","kind":"album","title":"Tajny album",
        "files":[{"mime":"image/jpeg","data":"SGVsbG8h"}]}]);
    let n=run(&mut e,json!({"op":"saveNote","bookId":book,"title":"Prywatna","body":content,"emoji":"","media":media}))["notes"][0].clone();
    let pass = json!({"op":"unlock","bookId":book,"password":"a long private password"});
    let search = json!({"op":"search","query":"prywatny"});
    let calendar = json!({"op":"calendar","month":"2028-02"});
    run(&mut e, pass.clone());
    let state = run(
        &mut e,
        json!({"op":"protect","id":n["id"],"revision":n["revision"],"hidden":true}),
    );
    assert_eq!(state["notes"], json!([]));
    assert_eq!(run(&mut e, search.clone()), json!([]));
    assert_eq!(run(&mut e, calendar.clone()), json!([]));
    let backup = run(&mut e, json!({"op":"export"}))["json"]
        .as_str()
        .unwrap()
        .to_owned();
    for secret in [
        content,
        "Prywatna",
        "Tajny album",
        "SGVsbG8h",
        "a long private password",
    ] {
        assert!(!backup.contains(secret));
    }
    drop(e);
    let mut e = Engine::open(dir.path())?;
    assert!(
        e.execute(json!({"op":"unlock","bookId":book,"password":"different password"}))
            .is_err()
    );
    let note = run(&mut e, pass.clone())["notes"][0].clone();
    assert_eq!(note["media"], media);
    assert_eq!(run(&mut e, search.clone())[0]["line"], 1);
    assert_eq!(run(&mut e, calendar)[0]["date"], "2028-02-19");
    run(&mut e, json!({"op":"lock"}));
    assert_eq!(run(&mut e, search), json!([]));
    assert!(e.execute(update(&note, "stale private edit")).is_err());
    let imported = run(&mut e, json!({"op":"import","json":backup}));
    assert_eq!(imported["books"].as_array().unwrap().len(), 2);
    assert_eq!(imported["notes"], json!([]));
    let mut unlock = pass;
    unlock["bookId"] = imported["books"][1]["id"].clone();
    assert_eq!(run(&mut e, unlock)["notes"][0]["body"], content);
    Ok(())
}

#[test]
fn recurrence_and_unicode_search() -> Result<()> {
    let dir = tempdir()?;
    let mut e = Engine::open(dir.path())?;
    let b = first(&mut e);
    add(
        &mut e,
        &b,
        "Łódź, zażółć\n@{2028-01-31|1m}\n@{2028-03-24|3d}\n@{2028-02-14|2w}\n@{2028-03-02|0m} @{2028-03-03|999d}",
    );
    let feb = run(&mut e, json!({"op":"calendar","month":"2028-02"}));
    assert_eq!(feb.as_array().unwrap().len(), 3);
    assert_eq!(feb[2]["date"], "2028-02-29");
    let mar = run(&mut e, json!({"op":"calendar","month":"2028-03"}));
    let dates = mar
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["date"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        dates,
        [
            "2028-03-13",
            "2028-03-24",
            "2028-03-27",
            "2028-03-27",
            "2028-03-30",
            "2028-03-31"
        ]
    );
    let hit = run(&mut e, json!({"op":"search","query":"LODZ zazolc"}));
    assert_eq!(hit[0]["text"], "Łódź, zażółć");
    assert_eq!(
        run(&mut e, json!({"op":"search","query":"ldzzc"}))[0]["line"],
        1
    );
    assert_eq!(
        run(&mut e, json!({"op":"search","query":"re:^Łódź,\\s+za.*ć$"}))[0]["line"],
        1
    );
    assert!(e.execute(json!({"op":"search","query":"re:["})).is_err());
    assert_eq!(run(&mut e, json!({"op":"search","query":"["})), json!([]));
    assert_eq!(
        run(
            &mut e,
            json!({"op":"search","query":"łódź","bookId":Id::new_v4()})
        ),
        json!([])
    );
    Ok(())
}

#[test]
fn p2p_round_trip_preserves_concurrent_edits_and_revokes_invites() -> Result<()> {
    let (dir1, dir2, dir3) = (tempdir()?, tempdir()?, tempdir()?);
    let mut owner = Engine::open(dir1.path())?;
    let mut phone = Engine::open(dir2.path())?;
    let mut guest = Engine::open(dir3.path())?;
    let b = first(&mut owner);
    let a = add(&mut owner, &b, &"a".repeat(80000));
    let address = TcpListener::bind("127.0.0.1:0")?.local_addr()?;
    let issued = run(
        &mut owner,
        json!({"op":"invite","bookId":b,"readOnly":false,"address":address}),
    );
    let invitation = &issued["invitation"];
    let rw = &invitation["code"];
    let writer = &invitation["id"];
    assert!(
        invitation["qr"]
            .as_str()
            .unwrap()
            .starts_with("iVBORw0KGgo")
    );
    assert_eq!(issued["books"][0]["devices"][0]["id"], *writer);
    assert!(issued["books"][0]["devices"][0]["name"].is_null());
    let ro = invite(&mut owner, &b, true);
    let paired = run(
        &mut phone,
        json!({"op":"join","invite":rw,"name":"Telefon"}),
    );
    assert!(guest.execute(json!({"op":"join","invite":rw})).is_err());
    let reader = run(&mut guest, json!({"op":"join","invite":ro,"name":"Gość"}));
    let devices = snapshot(&mut owner)["books"][0]["devices"].clone();
    assert_eq!(devices[0]["name"], "Telefon");
    assert!(devices[0]["expiresAt"].is_null());
    assert_eq!(devices[1]["name"], "Gość");
    assert_eq!(devices[1]["readOnly"], true);
    assert_eq!(paired["notes"][0]["body"], a["body"]);
    assert!(guest.execute(update(&reader["notes"][0], "no")).is_err());
    assert!(
        guest
            .execute(json!({"op":"invite","bookId":reader["createdId"],"readOnly":false}))
            .is_err()
    );
    run(&mut owner, update(&a, "desktop"));
    run(&mut phone, update(&paired["notes"][0], "telefon"));
    add(&mut owner, &b, "lokalna");
    add(&mut phone, &paired["createdId"], "mobilna");
    let sync = json!({"op":"sync","bookId":paired["createdId"]});
    let merged = run(&mut phone, sync.clone());
    assert_eq!(merged["notes"].as_array().unwrap().len(), 4);
    for text in ["desktop", "telefon", "lokalna", "mobilna"] {
        assert!(
            merged["notes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|n| n["body"] == text)
        );
    }
    assert_eq!(snapshot(&mut owner)["notes"].as_array().unwrap().len(), 4);
    let guest_sync = json!({"op":"sync","bookId":reader["createdId"]});
    assert_eq!(
        run(&mut guest, guest_sync.clone())["notes"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    let backup = run(&mut phone, json!({"op":"export"}));
    assert!(!backup["json"].as_str().unwrap().contains("127.0.0.1"));
    drop(owner);
    let mut owner = Engine::open(dir1.path())?;
    run(&mut phone, sync.clone());
    let revoked = run(
        &mut owner,
        json!({"op":"revokeDevice","bookId":b,"deviceId":writer}),
    );
    assert_eq!(revoked["books"][0]["devices"].as_array().unwrap().len(), 1);
    assert!(phone.execute(sync.clone()).is_err());
    run(&mut guest, guest_sync.clone());
    run(&mut owner, json!({"op":"disconnect","bookId":b}));
    assert!(phone.execute(sync).is_err());
    assert!(guest.execute(guest_sync).is_err());
    assert_eq!(snapshot(&mut phone)["notes"], merged["notes"]);
    Ok(())
}

#[test]
fn idle_media_compacts_and_restores_without_changing_sync_state() -> Result<()> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let dir = tempdir()?;
    let mut e = Engine::open(dir.path())?;
    let book = first(&mut e);
    let attachment = STANDARD.encode(vec![39; 64 * 1024]);
    let media = json!([{"id":"recording","kind":"audio","title":"Wiadomość","files":[{"mime":"audio/wav","data":attachment}]}]);
    let cmd = json!({"op":"saveNote","bookId":book,"title":"Audio","body":"!{recording}","emoji":"","media":media});
    run(&mut e, cmd);
    let mut old = (*e.db()?.library).clone();
    old.books[0].data.notes[0].modified = 1;
    let raw = archive::encode(&old, 1)?;
    e.db()?.commit(old)?;
    let path = dir.path().join("library.v1");
    assert!(fs::metadata(&path)?.len() < raw.len() as u64);
    drop(e);
    let mut e = Engine::open(dir.path())?;
    assert_eq!(snapshot(&mut e)["notes"][0]["media"], media);
    let before = run(&mut e, json!({"op":"export"}));
    run(&mut e, json!({"op":"touchMedia","mediaId":"recording"}));
    assert!(fs::metadata(path)?.len() >= raw.len() as u64);
    assert_eq!(run(&mut e, json!({"op":"export"})), before);
    Ok(())
}

#[test]
fn peer_delete_does_not_resurrect_unchanged_notes_or_erase_edits() -> Result<()> {
    let (one, two) = (tempdir()?, tempdir()?);
    let mut e = Engine::open(one.path())?;
    let mut f = Engine::open(two.path())?;
    let book = first(&mut e);
    let n = add(&mut e, &book, "zmiana");
    let gone = add(&mut e, &book, "do usunięcia");
    listen(&mut e, &book);
    let code = invite(&mut e, &book, false);
    let joined = run(&mut f, json!({"op":"join","invite":code}));
    for item in [n, gone] {
        run(
            &mut e,
            json!({"op":"deleteNote","id":item["id"],"revision":item["revision"]}),
        );
    }
    run(&mut f, update(&joined["notes"][0], "edited offline"));
    let cmd = json!({"op":"sync","bookId":joined["createdId"]});
    run(&mut f, cmd.clone());
    run(&mut f, cmd);
    for state in [snapshot(&mut e), snapshot(&mut f)] {
        assert_eq!(state["notes"].as_array().unwrap().len(), 1);
        assert_eq!(state["notes"][0]["body"], "edited offline");
    }
    Ok(())
}

#[test]
fn network_is_opt_in_and_private_only() {
    for ip in [
        "192.168.1.32",
        "10.0.0.1",
        "172.16.1.2",
        "100.64.0.1",
        "100.127.255.254",
        "fd7a:115c:a1e0::4",
        "fd12:3456:789a::2",
    ] {
        assert!(transport::local(ip.parse().unwrap()))
    }
    for ip in [
        "0.0.0.0",
        "::",
        "100.63.255.255",
        "100.128.0.1",
        "172.32.0.1",
        "1.1.1.1",
        "2001:db8::1",
        "169.254.169.254",
    ] {
        assert!(!transport::local(ip.parse().unwrap()))
    }
}

#[test]
fn calendar_points_to_the_chosen_inline_tag_after_an_emoji() -> Result<()> {
    let dir = tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let book = first(&mut engine);
    let line = "🌿 @{2028-04-02} lub @{2028-04-02|365d}";
    add(&mut engine, &book, line);
    let hits = run(&mut engine, json!({"op":"calendar","month":"2028-04"}));
    let source: Vec<u16> = line.encode_utf16().collect();
    let hits = hits.as_array().unwrap();
    assert_eq!(hits.len(), 2);
    for (hit, expected) in hits.iter().zip(["@{2028-04-02}", "@{2028-04-02|365d}"]) {
        let start = hit["column"].as_u64().unwrap() as usize;
        let length = hit["length"].as_u64().unwrap() as usize;
        assert_eq!(
            String::from_utf16(&source[start..start + length])?,
            expected
        );
    }
    Ok(())
}

#[test]
fn calendar_tracks_date_tags_on_kanban_cards() -> Result<()> {
    let dir = tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let book = first(&mut engine);
    let body = "Plan\n!{board}";
    let mut board = json!({"columns": [{
        "id": "todo", "title": "Do zrobienia", "cards": [
            {"id": "meeting", "text": "Spotkanie", "dateTag": "@{2028-01-31|1m}"},
            {"id": "legacy", "text": "Bez daty"}
        ]
    }]});
    let saved = run(
        &mut engine,
        json!({
            "op": "saveNote", "bookId": book, "title": "Plan", "body": body, "emoji": "",
            "media": [{"id": "board", "kind": "kanban", "title": "Kanban", "files": [], "text": board.to_string()}]
        }),
    );
    let note = saved["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|note| note["id"] == saved["createdId"])
        .unwrap();
    let february = json!({"op":"calendar","month":"2028-02"});
    let hits = run(&mut engine, february.clone());
    assert_eq!(hits.as_array().unwrap().len(), 1);
    assert_eq!(hits[0]["id"], note["id"]);
    assert_eq!(hits[0]["date"], "2028-02-29");
    assert_eq!(hits[0]["line"], 2);
    assert_eq!(hits[0]["length"], 0);
    assert_eq!(hits[0]["text"], "Kanban · Spotkanie");

    board["columns"][0]["cards"][0]["dateTag"] = json!("@{2028-02-10}");
    let mut cmd = update(note, body);
    cmd["media"][0]["text"] = json!(board.to_string());
    let saved = run(&mut engine, cmd);
    let hits = run(&mut engine, february.clone());
    assert_eq!(hits.as_array().unwrap().len(), 1);
    assert_eq!(hits[0]["date"], "2028-02-10");

    let current = saved["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|current| current["id"] == note["id"])
        .unwrap();
    let mut cmd = update(current, body);
    board["columns"][0]["cards"][0]
        .as_object_mut()
        .unwrap()
        .remove("dateTag");
    cmd["media"][0]["text"] = json!(board.to_string());
    run(&mut engine, cmd);
    assert_eq!(run(&mut engine, february), json!([]));
    Ok(())
}

#[test]
fn three_writers_merge_offline_then_resolve_overlapping_edits() -> Result<()> {
    let (a, b, c) = (tempdir()?, tempdir()?, tempdir()?);
    let mut host = Engine::open(a.path())?;
    let mut phone = Engine::open(b.path())?;
    let mut tablet = Engine::open(c.path())?;
    let book = first(&mut host);
    let note = add(&mut host, &book, "a\nb\nc");
    listen(&mut host, &book);
    let phone_invite = invite(&mut host, &book, false);
    let tablet_invite = invite(&mut host, &book, false);
    let p = run(&mut phone, json!({"op":"join","invite":phone_invite}));
    let t = run(&mut tablet, json!({"op":"join","invite":tablet_invite}));
    let ps = json!({"op":"sync","bookId":p["createdId"]});
    let ts = json!({"op":"sync","bookId":t["createdId"]});
    run(&mut host, update(&note, "A\nb\nc"));
    run(&mut phone, update(&p["notes"][0], "a\nb\nC"));
    let mut rename = update(&t["notes"][0], "a\nb\nc");
    rename["title"] = json!("Tytuł");
    run(&mut tablet, rename);
    run(&mut phone, ps.clone());
    run(&mut tablet, ts.clone());
    let state = run(&mut phone, ps.clone());
    assert_eq!(state["notes"].as_array().unwrap().len(), 1);
    assert_eq!(state["notes"][0]["body"], "A\nb\nC");
    assert_eq!(state["notes"][0]["title"], "Tytuł");
    run(&mut phone, update(&state["notes"][0], "telefon"));
    let current = snapshot(&mut host)["notes"][0].clone();
    run(&mut host, update(&current, "desktop"));
    let versions = run(&mut phone, ps.clone());
    let variant = &versions["notes"][1];
    assert_eq!(variant["conflictOf"], note["id"]);
    let mut choose = json!({"op":"resolveConflict","id":variant["id"],"revision":variant["revision"],
        "originalRevision":current["revision"],"keepVariant":true});
    assert!(phone.execute(choose.clone()).is_err());
    choose["originalRevision"] = versions["notes"][0]["revision"].clone();
    run(&mut phone, choose);
    run(&mut phone, ps);
    for state in [snapshot(&mut host), run(&mut tablet, ts)] {
        assert_eq!(state["notes"].as_array().unwrap().len(), 1);
        assert_eq!(state["notes"][0]["body"], "telefon");
        assert_eq!(state["notes"][0]["id"], note["id"]);
    }
    Ok(())
}

#[test]
fn live_edits_merge_within_a_unicode_line_and_preserve_collisions() -> Result<()> {
    let dir = tempdir()?;
    let mut host = Engine::open(dir.path())?;
    let book = first(&mut host);
    let note = add(&mut host, &book, "☕ rano i wieczorem");
    run(&mut host, update(&note, "☕ rano i nocą"));
    let mut live = update(&note, "🍵 rano i wieczorem");
    live["base"] =
        json!({"title":note["title"],"body":note["body"],"emoji":note["emoji"],"media":[]});
    let merged = run(&mut host, live.clone());
    assert_eq!(merged["notes"][0]["body"], "🍵 rano i nocą");
    live["body"] = json!("🥐 rano i wieczorem");
    let conflict = run(&mut host, live);
    assert_eq!(conflict["notes"][1]["conflictOf"], note["id"]);
    Ok(())
}

#[test]
fn hiding_while_a_peer_is_editing_preserves_private_edits() -> Result<()> {
    let (a, b) = (tempdir()?, tempdir()?);
    let mut host = Engine::open(a.path())?;
    let mut phone = Engine::open(b.path())?;
    let book = first(&mut host);
    let note = add(&mut host, &book, "przed");
    listen(&mut host, &book);
    let code = invite(&mut host, &book, false);
    let joined = run(&mut phone, json!({"op":"join","invite":code}));
    run(
        &mut host,
        json!({"op":"unlock","bookId":book,"password":"wspolne haslo"}),
    );
    run(
        &mut host,
        json!({"op":"protect","id":note["id"],"revision":note["revision"],"hidden":true}),
    );
    run(&mut phone, update(&joined["notes"][0], "prywatna zmiana"));
    let sync = json!({"op":"sync","bookId":joined["createdId"]});
    assert!(phone.execute(sync.clone()).is_err());
    run(
        &mut phone,
        json!({"op":"unlock","bookId":joined["createdId"],"password":"wspolne haslo"}),
    );
    let state = run(&mut phone, sync);
    assert_eq!(state["notes"][0]["body"], "prywatna zmiana");
    assert_eq!(state["notes"][0]["hidden"], true);
    assert_eq!(snapshot(&mut host)["notes"], json!([]));
    let backup = run(&mut host, json!({"op":"export"}));
    assert!(!backup["json"].as_str().unwrap().contains("prywatna zmiana"));
    Ok(())
}

#[test]
fn live_poll_merges_two_edits_in_a_sentence() -> Result<()> {
    let (a, b) = (tempdir()?, tempdir()?);
    let mut host = Engine::open(a.path())?;
    let mut phone = Engine::open(b.path())?;
    let book = first(&mut host);
    let n = add(&mut host, &book, "Dziś ☕ o ósmej");
    listen(&mut host, &book);
    let code = invite(&mut host, &book, false);
    let p = run(&mut phone, json!({"op":"join","invite":code}));
    let poll = json!({"op":"sync","bookId":p["createdId"],"changesOnly":true});
    assert!(run(&mut phone, poll.clone()).is_null());
    run(&mut host, update(&n, "Jutro ☕ o ósmej"));
    run(&mut phone, update(&p["notes"][0], "Dziś ☕ o dziewiątej"));
    let merged = run(&mut phone, poll.clone());
    assert_eq!(merged["notes"].as_array().unwrap().len(), 1);
    assert_eq!(merged["notes"][0]["body"], "Jutro ☕ o dziewiątej");
    assert_eq!(
        snapshot(&mut host)["notes"][0]["body"],
        merged["notes"][0]["body"]
    );
    assert!(run(&mut phone, poll).is_null());
    Ok(())
}

#[test]
fn incremental_snapshots_reuse_rows_in_the_requested_client_order() -> Result<()> {
    let dir = tempdir()?;
    let mut e = Engine::open(dir.path())?;
    let book = first(&mut e);
    let a = add(&mut e, &book, "a");
    let b = add(&mut e, &book, "b");
    let base = run(&mut e, json!({"op":"snapshot","snapshotBase":null}));
    let reordered = run(
        &mut e,
        json!({"op":"move","id":b["id"],"direction":-1,"snapshotBase":base["snapshotToken"]}),
    );
    assert_eq!(reordered["notes"], json!([1, 0]));
    let mut edit = update(&a, "edit");
    edit["snapshotBase"] = reordered["snapshotToken"].clone();
    let changed = run(&mut e, edit);
    assert_eq!(changed["notes"][0], 0);
    assert_eq!(changed["notes"][1]["body"], "edit");
    let stale = run(
        &mut e,
        json!({"op":"snapshot","snapshotBase":base["snapshotToken"]}),
    );
    assert_eq!(stale["notes"][0]["id"], b["id"]);
    Ok(())
}

#[test]
fn text_autosave_omits_unchanged_attachments_and_requests_full_data_for_stale_edits() -> Result<()>
{
    let dir = tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let book = first(&mut engine);
    let media = json!([{"id":"photo","kind":"album","title":"Album","files":[{"mime":"image/jpeg","data":"SGVsbG8=","preview":"SGk="}]}]);
    let first = run(
        &mut engine,
        json!({"op":"saveNote","bookId":book,"title":"Foto","body":"","emoji":"","media":media,"snapshotBase":null}),
    );
    let mut edit = update(&first["notes"][0], "podpis");
    edit["media"] = json!([]);
    edit["inheritMedia"] = json!(true);
    edit["snapshotBase"] = first["snapshotToken"].clone();
    let changed = run(&mut engine, edit.clone());
    assert_eq!(changed["notes"][0]["media"], 0);
    assert_eq!(run(&mut engine, edit), json!({"needsMedia":true}));
    drop(engine);
    let mut reopened = Engine::open(dir.path())?;
    assert_eq!(snapshot(&mut reopened)["notes"][0]["media"], media);
    Ok(())
}

#[test]
fn sheet_scene_and_pages_round_trip_together() -> Result<()> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let dir = tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let book = first(&mut engine);
    let scene = STANDARD.encode(br#"{"version":1,"elements":[],"files":{}}"#);
    let media = json!([{"id":"paper","kind":"sheet","title":"Kartka","files":[
        {"mime":"application/vnd.notatnik.sheet+json","data":scene},
        {"mime":"image/jpeg","page":0,"data":STANDARD.encode([0xff,0xd8,0xff,0xd9])},
        {"mime":"image/jpeg","page":800,"data":STANDARD.encode([0xff,0xd8,0xff,0xd9])}
    ]}]);
    let save = json!({"op":"saveNote","bookId":book,"title":"Zadanie","emoji":"","body":"!{paper}","media":media});
    run(&mut engine, save.clone());
    drop(engine);
    let mut engine = Engine::open(dir.path())?;
    assert_eq!(snapshot(&mut engine)["notes"][0]["media"], media);
    let backup = run(&mut engine, json!({"op":"export"}))["json"].clone();
    assert_eq!(
        run(&mut engine, json!({"op":"import","json":backup}))["notes"][1]["media"],
        media
    );
    let peer_dir = tempdir()?;
    let mut peer = Engine::open(peer_dir.path())?;
    listen(&mut engine, &book);
    let read_only = invite(&mut engine, &book, true);
    let paired = run(&mut peer, json!({"op":"join","invite":read_only}));
    assert_eq!(paired["notes"][0]["media"], media);
    assert!(peer.execute(update(&paired["notes"][0], "edytuj")).is_err());
    let mut unordered = save.clone();
    unordered["media"][0]["files"][2]["page"] = json!(0);
    assert!(engine.execute(unordered).is_err());
    let mut invalid = save;
    invalid["media"][0]["files"][0]["data"] = json!(STANDARD.encode(b"{}"));
    assert!(engine.execute(invalid).is_err());
    Ok(())
}

fn minimal_two_page_pdf(page1: &str, page2: &str) -> Vec<u8> {
    let mut pdf = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets = vec![0usize];
    let mut push_obj = |body: String| {
        offsets.push(pdf.len());
        let id = offsets.len() - 1;
        pdf.extend_from_slice(format!("{id} 0 obj\n{body}\nendobj\n").as_bytes());
    };
    push_obj("<< /Type /Catalog /Pages 2 0 R >>".into());
    push_obj("<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".into());
    push_obj("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 7 0 R >> >> >>".into());
    let s1 = format!("BT /F1 14 Tf 72 720 Td ({page1}) Tj ET");
    push_obj(format!(
        "<< /Length {} >>\nstream\n{s1}\nendstream",
        s1.len()
    ));
    push_obj("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R /Resources << /Font << /F1 7 0 R >> >> >>".into());
    let s2 = format!("BT /F1 14 Tf 72 720 Td ({page2}) Tj ET");
    push_obj(format!(
        "<< /Length {} >>\nstream\n{s2}\nendstream",
        s2.len()
    ));
    push_obj("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into());
    let xref_pos = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n", offsets.len()).as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for off in offsets.iter().skip(1) {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            offsets.len()
        )
        .as_bytes(),
    );
    pdf
}

#[test]
fn pdf_annotations_validate_and_survive_reopening_the_library() -> Result<()> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let dir = tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let book = first(&mut engine);
    let annotations = json!([
        {"page":1,"kind":"ink","points":[[0.125,0.375],[0.25,0.375]]},
        {"page":2,"kind":"highlight","rects":[[0.25,0.125,0.625,0.25]]}
    ]);
    let save = json!({
        "op":"saveNote","bookId":book,"title":"Dokument","emoji":"","body":"!{doc}",
        "media":[{"id":"doc","kind":"pdf","title":"PDF","pdfAnnotations":annotations,
          "files":[{"mime":"application/pdf","data":STANDARD.encode(minimal_two_page_pdf("a", "b"))}]}]
    });

    let mut invalid = save.clone();
    invalid["media"][0]["pdfAnnotations"][1]["rects"][0][2] = json!(1.5);
    assert!(engine.execute(invalid).is_err());
    run(&mut engine, save);
    drop(engine);

    let mut engine = Engine::open(dir.path())?;
    assert_eq!(
        snapshot(&mut engine)["notes"][0]["media"][0]["pdfAnnotations"],
        annotations
    );
    Ok(())
}

#[test]
fn pdf_extraction_indexing_and_transcript_search() -> Result<()> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let dir = tempfile::tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let snap = run(&mut engine, json!({"op":"snapshot"}));
    let book = snap["books"][0]["id"].as_str().unwrap().to_owned();

    // 1. Save a note with an embedded 2-page PDF (omitting pages/text so core auto-extracts!)
    let pdf_bytes = minimal_two_page_pdf(
        "Wyklad 1 Algorytmy grafowe",
        "Zaliczenie projektu termin 20 grudnia",
    );
    let pdf_b64 = STANDARD.encode(&pdf_bytes);
    let save_pdf = run(
        &mut engine,
        json!({
            "op":"saveNote","bookId":book,"title":"Sylabus Algorytmy","emoji":"📚",
            "body":"Materiały z wykładu\n!{sylabus}\n- [ ] Oddać projekt @{2026-12-17}",
            "media":[{"id":"sylabus","kind":"pdf","title":"Sylabus.pdf","files":[{"mime":"application/pdf","data":pdf_b64}]}]
        }),
    );
    let pdf_note_id = save_pdf["createdId"].as_str().unwrap().to_owned();
    let saved_media = &save_pdf["notes"][0]["media"][0];
    assert_eq!(saved_media["pages"], 2);
    assert!(
        saved_media["text"]
            .as_str()
            .unwrap()
            .contains("Zaliczenie projektu")
    );

    // 2. Regular Ctrl+K search finds content inside PDF page 2
    let hits = run(&mut engine, json!({"op":"search","query":"zaliczenie"}));
    assert!(
        hits.as_array()
            .unwrap()
            .iter()
            .any(|h| h["id"] == pdf_note_id && h["text"].as_str().unwrap().contains("str. 2"))
    );

    // 3. Reject fake PDF payload
    assert!(
        engine
            .execute(json!({
                "op":"saveNote","bookId":book,"title":"Bad","emoji":"","body":"",
                "media":[{"id":"bad","kind":"pdf","title":"Fake.pdf","files":[{"mime":"application/pdf","data":STANDARD.encode(b"not a pdf")}]}]
            }))
            .is_err()
    );

    // 4. Voice transcript caching (SetTranscript) + search indexing
    let voice_snap = run(
        &mut engine,
        json!({
            "op":"saveNote","bookId":book,"title":"Zakupy","emoji":"🛒",
            "body":"- [ ] Kupić mleko\n- [ ] Kupić kawę\n!{v1}",
            "media":[{"id":"v1","kind":"audio","title":"Notatka głosowa","files":[{"mime":"audio/wav","data":STANDARD.encode(b"RIFF\0\0\0\0WAVE")}]}]
        }),
    );
    let voice_note_id = voice_snap["createdId"].as_str().unwrap().to_owned();
    let after_tr = run(
        &mut engine,
        json!({"op":"setTranscript","noteId":voice_note_id,"mediaId":"v1","transcript":"Pamiętaj odebrać paczkę z paczkomatu przed osiemnastą"}),
    );
    assert_eq!(
        after_tr["notes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == voice_note_id)
            .unwrap()["media"][0]["transcript"],
        "Pamiętaj odebrać paczkę z paczkomatu przed osiemnastą"
    );
    let tr_search = run(&mut engine, json!({"op":"search","query":"paczkomat"}));
    assert!(
        tr_search
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h["id"] == voice_note_id)
    );
    Ok(())
}

#[test]
fn replaces_voice_note_with_editable_text_in_place() -> Result<()> {
    let dir = tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let book = first(&mut engine);
    let saved = run(
        &mut engine,
        json!({
            "op": "saveNote", "bookId": book, "title": "Wykład", "emoji": "",
            "body": "Wstęp\n\t!{voice}\nKoniec\n!{other}",
            "media": [
                {"id":"voice","kind":"audio","title":"Głosówka","transcript":"[00:00] Pierwszy fragment.\n[1:03:20] Spotkanie @{2026-12-17}.","files":[{"mime":"audio/mpeg","data":"AAAA"}]},
                {"id":"other","kind":"audio","title":"Drugie nagranie","files":[{"mime":"audio/mpeg","data":"AAAA"}]}
            ]
        }),
    );
    let note_id = saved["createdId"].as_str().unwrap();
    assert!(
        engine
            .execute(json!({
                "op":"convertAudioToText","noteId":note_id,"mediaId":"other","plain":true
            }))
            .is_err()
    );
    let converted = run(
        &mut engine,
        json!({
            "op":"convertAudioToText","noteId":note_id,"mediaId":"voice","plain":true
        }),
    );
    let note = converted["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|note| note["id"] == note_id)
        .unwrap();
    assert_eq!(
        note["body"],
        "Wstęp\n\tPierwszy fragment.\n\tSpotkanie @{2026-12-17}.\nKoniec\n!{other}"
    );
    let media = note["media"].as_array().unwrap();
    assert_eq!(media.len(), 1);
    assert_eq!(media[0]["id"], "other");
    Ok(())
}

#[test]
fn audio_to_text_block_conversion_and_retention_cleanup() -> Result<()> {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;

    let dir = tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let book = first(&mut engine);

    let big_payload = STANDARD.encode(vec![0x55u8; 2 * 1024 * 1024]); // 2 MiB audio
    let small_payload = STANDARD.encode(vec![0x44u8; 32 * 1024]); // 32 KiB audio
    let old_ts = 1_700_000_000_000u64;

    let snap = run(
        &mut engine,
        json!({
            "op":"saveNote","bookId":book,"title":"Wykłady","emoji":"🎓",
            "body":"!{a_big}\n!{a_small}\n!{a_keep}\n!{a_notr}\n!{a_manual}",
            "media":[
                {"id":"a_big","kind":"audio","title":"Wykład 1","durationSecs":3600,"recordedAt":old_ts,"transcript":"[00:00] Algorytmy grafowe i drzewa rozpinające.","files":[{"mime":"audio/mpeg","data":big_payload}]},
                {"id":"a_small","kind":"audio","title":"Krótka","durationSecs":20,"recordedAt":old_ts,"transcript":"Krótka notatka.","files":[{"mime":"audio/mpeg","data":small_payload}]},
                {"id":"a_keep","kind":"audio","title":"Ważny wywiad","durationSecs":3600,"recordedAt":old_ts,"audioPolicy":"keep","transcript":"Wywiad zachowany na zawsze.","files":[{"mime":"audio/mpeg","data":big_payload}]},
                {"id":"a_notr","kind":"audio","title":"Bez transkrypcji","durationSecs":1800,"recordedAt":old_ts,"audioPolicy":"auto7","files":[{"mime":"audio/mpeg","data":big_payload}]},
                {"id":"a_manual","kind":"audio","title":"Wykład 2","durationSecs":2700,"recordedAt":old_ts,"transcript":"[00:00] Sieci neuronowe i propagacja wsteczna.","files":[{"mime":"audio/mpeg","data":small_payload}]}
            ]
        }),
    );
    let note_id = snap["createdId"].as_str().unwrap().to_owned();

    // Cannot convert untranscribed audio to text block
    assert!(
        engine
            .execute(json!({"op":"convertAudioToText","noteId":note_id,"mediaId":"a_notr"}))
            .is_err()
    );

    // Manual conversion strips audio, keeps duration & transcript, remains searchable
    let after_manual = run(
        &mut engine,
        json!({"op":"convertAudioToText","noteId":note_id,"mediaId":"a_manual"}),
    );
    let note = after_manual["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == note_id)
        .unwrap();
    let converted = note["media"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "a_manual")
        .unwrap();
    assert_eq!(converted["kind"], "transcript");
    assert_eq!(converted["files"].as_array().unwrap().len(), 0);
    assert_eq!(converted["durationSecs"], 2700);
    assert!(
        run(&mut engine, json!({"op":"search","query":"propagacja"}))
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h["id"] == note_id && h["text"].as_str().unwrap().contains("Wykład 2"))
    );

    // Enable global 30-day auto-cleanup for audio >= 1 MB
    run(
        &mut engine,
        json!({"op":"settings","language":"pl","theme":"light","sleepDays":30,"audioCleanupDays":30,"audioCleanupMinMb":1}),
    );
    // Sweep at +31 days
    let swept = run(
        &mut engine,
        json!({"op":"sweepAudioCleanup","nowMs": old_ts + 31 * 86_400_000}),
    );
    let media = swept["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == note_id)
        .unwrap()["media"]
        .as_array()
        .unwrap();
    let kind_of = |id: &str| {
        media.iter().find(|m| m["id"] == id).unwrap()["kind"]
            .as_str()
            .unwrap()
    };
    assert_eq!(kind_of("a_big"), "transcript"); // >= 1 MB & > 30d & transcribed -> converted!
    assert_eq!(kind_of("a_small"), "audio"); // < 1 MB -> kept!
    assert_eq!(kind_of("a_keep"), "audio"); // pinned "keep" -> kept!
    assert_eq!(kind_of("a_notr"), "audio"); // no transcript -> NEVER stripped!

    // Per-clip policy overrides global size threshold
    run(
        &mut engine,
        json!({"op":"setAudioPolicy","noteId":note_id,"mediaId":"a_small","policy":"auto7"}),
    );
    let swept2 = run(
        &mut engine,
        json!({"op":"sweepAudioCleanup","nowMs": old_ts + 10 * 86_400_000}),
    );
    let media2 = swept2["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == note_id)
        .unwrap()["media"]
        .as_array()
        .unwrap();
    assert_eq!(
        media2.iter().find(|m| m["id"] == "a_small").unwrap()["kind"],
        "transcript"
    );

    // Spoken date extraction in voice transcripts feeds directly into Calendar!
    // 2026-12-14 12:00:00 UTC (Monday) = 1797249600000 ms
    let mon_ms = 1_797_249_600_000u64;
    let reminder_snap = run(
        &mut engine,
        json!({
            "op":"saveNote","bookId":book,"title":"Sprawy","emoji":"🐱",
            "body":"!{v_date}",
            "media":[{"id":"v_date","kind":"audio","title":"Przypomnienie","recordedAt":mon_ms,"files":[{"mime":"audio/mpeg","data":small_payload}]}]
        }),
    );
    let rem_id = reminder_snap["createdId"].as_str().unwrap().to_owned();
    let after_spoken = run(
        &mut engine,
        json!({
            "op":"setTranscript","noteId":rem_id,"mediaId":"v_date",
            "transcript":"Jutro trzeba kupić masło, a w czwartek jechać z kotem do weterynarza."
        }),
    );
    let saved_tr = after_spoken["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == rem_id)
        .unwrap()["media"][0]["transcript"]
        .as_str()
        .unwrap();
    assert!(saved_tr.contains("@{2026-12-15}"), "got: {saved_tr}");
    assert!(saved_tr.contains("@{2026-12-17}"), "got: {saved_tr}");

    let dec = run(&mut engine, json!({"op":"calendar","month":"2026-12"}));
    let dec_arr = dec.as_array().unwrap();
    assert!(
        dec_arr
            .iter()
            .any(|ev| ev["id"] == rem_id && ev["date"] == "2026-12-15")
    );
    assert!(
        dec_arr
            .iter()
            .any(|ev| ev["id"] == rem_id && ev["date"] == "2026-12-17")
    );

    let parsed = run(
        &mut engine,
        json!({"op":"parseDates","text":"jutro trzeba kupić masło","anchorMs":mon_ms}),
    );
    assert_eq!(parsed["text"], "@{2026-12-15} trzeba kupić masło");
    Ok(())
}

#[test]
fn date_suggestions_return_utf16_offsets_without_creating_calendar_entries() -> Result<()> {
    let dir = tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let book = first(&mut engine);
    let text = "📌 Łódź, jutro i pojutrze.";
    add(&mut engine, &book, text);
    let found = run(
        &mut engine,
        json!({"op":"dateSuggestions","text":text,"anchorDate":"2026-12-14"}),
    );
    assert_eq!(
        found["matches"],
        json!([
            {"start": 9, "end": 14, "tag": "@{2026-12-15}"},
            {"start": 17, "end": 25, "tag": "@{2026-12-16}"}
        ])
    );
    assert_eq!(snapshot(&mut engine)["notes"][0]["body"], text);
    assert_eq!(
        run(&mut engine, json!({"op":"calendar","month":"2026-12"})),
        json!([])
    );
    Ok(())
}

#[test]
fn sheet_markers_are_indexed_with_nested_breadcrumbs_and_searchable() -> Result<()> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let dir = tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let book = first(&mut engine);
    let scene = json!({
        "version": 1,
        "paper": "dots",
        "elements": [],
        "files": {},
        "markers": [
            {"id": "ch1", "title": "Dział 1: Elektrostatyka", "parentId": null, "order": 0, "y": 80.0},
            {"id": "t1", "title": "Prawo Gaussa", "parentId": "ch1", "order": 0, "y": 240.0},
            {"id": "z3", "title": "Zadanie 3 (kula)", "parentId": "t1", "order": 0, "y": 1450.5},
            {"id": "cycA", "title": "Pętla A", "parentId": "cycB", "order": 1, "y": 10.0},
            {"id": "cycB", "title": "Pętla B", "parentId": "cycA", "order": 2, "y": 20.0}
        ]
    });
    let scene_b64 = STANDARD.encode(serde_json::to_vec(&scene)?);
    let jpeg_b64 = STANDARD.encode([0xffu8, 0xd8, 0xff, 0xe0, 0x00, 0x10]);
    let saved = run(
        &mut engine,
        json!({
            "op": "saveNote",
            "bookId": book,
            "title": "Fizyka lista 2",
            "emoji": "⚡",
            "body": "Wstęp\n!{sheet1}",
            "media": [{
                "id": "sheet1",
                "kind": "sheet",
                "title": "Rozwiązania",
                "files": [
                    {"mime": "application/vnd.notatnik.sheet+json", "data": scene_b64},
                    {"mime": "image/jpeg", "page": 0, "data": jpeg_b64}
                ]
            }]
        }),
    );
    let note_id = saved["createdId"].as_str().unwrap().to_owned();

    // Direct title search (diacritic-insensitive)
    let hits = run(&mut engine, json!({"op": "search", "query": "zadanie 3"}));
    let hit = hits
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["markerId"] == "z3")
        .expect("marker hit should be present");
    assert_eq!(hit["id"], note_id);
    assert_eq!(hit["mediaId"], "sheet1");
    assert_eq!(hit["markerY"], 1450.5);
    assert_eq!(hit["line"], 2);
    assert!(
        hit["text"]
            .as_str()
            .unwrap()
            .contains("Dział 1: Elektrostatyka › Prawo Gaussa › Zadanie 3 (kula)")
    );

    // Multi-token search across chapter + exercise title
    let multi = run(&mut engine, json!({"op": "search", "query": "dzial kula"}));
    assert!(
        multi
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h["markerId"] == "z3")
    );

    // Regex search on markers works and cyclic parentIds never hang
    let re_hits = run(
        &mut engine,
        json!({"op": "search", "query": "re:Gaussa.*kula"}),
    );
    assert!(
        re_hits
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h["markerId"] == "z3")
    );
    Ok(())
}

#[test]
fn calendar_extracts_polish_inline_times_and_sorts_entries() -> Result<()> {
    let dir = tempdir()?;
    let mut e = Engine::open(dir.path())?;
    let b = first(&mut e);
    add(
        &mut e,
        &b,
        concat!(
            "wyniesc smieci o 19 @{2026-12-15}\n",
            "praca od 10:00 do 18 @{2026-12-15}\n",
            "szkoła od ósmej do 21:37 @{2026-12-15}\n",
            "wyjazd rodzinny 16-18 @{2026-12-15}\n",
            "całodniowe wydarzenie @{2026-12-15}\n",
            "spotkanie o 12:00 bez tagu daty\n",
            "16:00-19:00 @{2026-12-16}"
        ),
    );
    let dec = run(&mut e, json!({"op":"calendar","month":"2026-12"}));
    let items = dec.as_array().unwrap();
    let day15: Vec<&Value> = items.iter().filter(|x| x["date"] == "2026-12-15").collect();
    assert_eq!(day15.len(), 5);
    assert_eq!(day15[0]["startTime"], "08:00");
    assert_eq!(day15[0]["endTime"], "21:37");
    assert_eq!(day15[0]["timeLabel"], "08:00–21:37");

    assert_eq!(day15[1]["startTime"], "10:00");
    assert_eq!(day15[1]["endTime"], "18:00");
    assert_eq!(day15[1]["timeLabel"], "10:00–18:00");

    assert_eq!(day15[2]["startTime"], "16:00");
    assert_eq!(day15[2]["endTime"], "18:00");
    assert_eq!(day15[2]["timeLabel"], "16:00–18:00");

    assert_eq!(day15[3]["startTime"], "19:00");
    assert!(day15[3].get("endTime").is_none());
    assert_eq!(day15[3]["timeLabel"], "19:00");

    // Untimed event comes after timed events on the same day
    assert!(day15[4].get("startTime").is_none());
    assert!(day15[4].get("timeLabel").is_none());

    let day16: Vec<&Value> = items.iter().filter(|x| x["date"] == "2026-12-16").collect();
    assert_eq!(day16.len(), 1);
    assert_eq!(day16[0]["startTime"], "16:00");
    assert_eq!(day16[0]["endTime"], "19:00");
    assert_eq!(day16[0]["timeLabel"], "16:00–19:00");
    Ok(())
}

#[test]
fn notebook_variables_replay_dated_declarations_and_follow_the_vault() -> Result<()> {
    let dir = tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let book = first(&mut engine);
    let book_key = book.as_str().unwrap();
    let reader = add(&mut engine, &book, "Wydatki: $wydatki");
    let zero = add(&mut engine, &book, "@x");
    let first = add(
        &mut engine,
        &book,
        "🌿 @wydatki = 34\n$obecnytemat = \"renesans\"",
    );
    let later = add(
        &mut engine,
        &book,
        "$wydatki += 15\n$wplywy = 100\nSaldo $wplywy - $wydatki",
    );
    let initial = snapshot(&mut engine);
    let scope = &initial["variables"][book_key];
    let history = scope["history"]["wydatki"].as_array().unwrap();
    assert_eq!(scope["values"]["wydatki"].as_f64(), Some(49.));
    assert_eq!(scope["values"]["obecnytemat"], "renesans");
    assert_eq!(
        scope["notes"][zero["id"].as_str().unwrap()]["0"][0]["value"].as_f64(),
        Some(0.)
    );
    assert_eq!(
        scope["notes"][first["id"].as_str().unwrap()]["0"][0]["value"].as_f64(),
        Some(49.)
    );
    assert_eq!(history[0]["chip"]["value"].as_f64(), Some(34.));
    let reader_id = reader["id"].as_str().unwrap();
    assert_eq!(
        scope["notes"][reader_id]["0"][0]["value"].as_f64(),
        Some(49.)
    );
    assert_eq!(
        scope["notes"][later["id"].as_str().unwrap()]["2"][0]["value"].as_f64(),
        Some(51.)
    );
    assert_eq!(history[0]["chip"]["start"], 3);
    assert_eq!(history[0]["before"], "🌿 ");
    assert_eq!(history[1]["chip"]["operation"], "add");
    assert!(history[0]["modified"].as_u64() < history[1]["modified"].as_u64());

    let other = run(
        &mut engine,
        json!({"op":"createBook","name":"Inny","color":"#5b83cd"}),
    )["createdId"]
        .clone();
    add(&mut engine, &other, "$wydatki = 900");
    let updated = run(
        &mut engine,
        update(
            &first,
            "Nagłówek\n🌿 @wydatki = 34\n$obecnytemat = \"renesans\"",
        ),
    );
    let scope = &updated["variables"][book_key];
    assert_eq!(scope["values"]["wydatki"].as_f64(), Some(49.));
    assert_eq!(
        scope["history"]["wydatki"][0]["modified"],
        history[0]["modified"]
    );
    assert_eq!(scope["history"]["wydatki"][0]["line"], 1);

    let preview = run(
        &mut engine,
        json!({"op":"previewVariables","bookId":book,"id":later["id"],"title":"Test","body":"$wydatki *= 2"}),
    );
    assert_eq!(preview["values"]["wydatki"].as_f64(), Some(68.));
    assert_eq!(
        preview["notes"][reader_id]["0"][0]["value"].as_f64(),
        Some(68.)
    );

    let new_draft = run(
        &mut engine,
        json!({
            "op":"previewVariables","bookId":book,"title":"Test","body":"$saldo = $wplywy - $wydatki + $wydatki"
        }),
    );
    let formula = &new_draft["notes"][""]["0"][0];
    assert_eq!(formula["value"].as_f64(), Some(100.));
    assert_eq!(
        formula["occurrences"],
        json!([
            {"start":0,"end":6,"name":"saldo"},
            {"start":9,"end":16,"name":"wplywy"},
            {"start":19,"end":27,"name":"wydatki"},
            {"start":30,"end":38,"name":"wydatki"},
        ])
    );
    assert_eq!(new_draft["history"]["wydatki"].as_array().unwrap().len(), 2);
    assert_eq!(
        snapshot(&mut engine)["variables"][book_key]["values"]["wydatki"].as_f64(),
        Some(49.)
    );

    run(
        &mut engine,
        json!({"op":"unlock","bookId":book,"password":"test-private-variables"}),
    );
    let first_id = first["id"].as_str().unwrap();
    let updated_note = updated["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|note| note["id"] == first_id)
        .unwrap();
    let hidden = run(
        &mut engine,
        json!({"op":"protect","id":first_id,"revision":updated_note["revision"],"hidden":true}),
    );
    let locked_scope = &hidden["variables"][book_key];
    assert!(locked_scope["values"]["wydatki"].is_null());
    assert!(locked_scope["history"]["obecnytemat"].is_null());
    assert_eq!(
        locked_scope["history"]["wydatki"][0]["chip"]["problem"],
        "undefined"
    );
    let unlocked = run(
        &mut engine,
        json!({"op":"unlock","bookId":book,"password":"test-private-variables"}),
    );
    assert_eq!(
        unlocked["variables"][book_key]["values"]["wydatki"].as_f64(),
        Some(49.)
    );
    assert_eq!(
        unlocked["variables"][book_key]["history"]["wydatki"][0]["modified"],
        history[0]["modified"]
    );
    Ok(())
}

#[test]
fn shared_variables_keep_both_dated_operations_after_an_offline_merge() -> Result<()> {
    let owner_dir = tempdir()?;
    let peer_dir = tempdir()?;
    let mut owner = Engine::open(owner_dir.path())?;
    let mut peer = Engine::open(peer_dir.path())?;
    let book = first(&mut owner);
    let note = add(&mut owner, &book, "Pierwszy\n$x = 4\nDrugi");
    listen(&mut owner, &book);
    let invite_code = invite(&mut owner, &book, false);
    let joined = run(&mut peer, json!({"op":"join","invite":invite_code}));
    let peer_book = &joined["createdId"];
    let host_edit = run(&mut owner, update(&note, "Pierwszy $x *= 3\n$x = 4\nDrugi"));
    let peer_edit = run(
        &mut peer,
        update(&joined["notes"][0], "Pierwszy\n$x = 4\nDrugi $x += 2"),
    );
    let sync = json!({"op":"sync","bookId":peer_book});
    let merged = run(&mut peer, sync.clone());
    let host_history = &host_edit["variables"][book.as_str().unwrap()]["history"]["x"];
    let peer_history = &peer_edit["variables"][peer_book.as_str().unwrap()]["history"]["x"];
    let scope = &merged["variables"][peer_book.as_str().unwrap()];
    assert_eq!(scope["values"]["x"].as_f64(), Some(14.));
    assert_eq!(
        scope["history"]["x"][1]["modified"],
        host_history[1]["modified"]
    );
    assert_eq!(
        scope["history"]["x"][2]["modified"],
        peer_history[1]["modified"]
    );
    assert_eq!(
        run(&mut peer, sync)["variables"][peer_book.as_str().unwrap()],
        *scope
    );
    assert_eq!(
        snapshot(&mut owner)["variables"][book.as_str().unwrap()],
        *scope
    );
    Ok(())
}

#[test]
fn kanban_with_canvas_and_heading_links_round_trips() -> Result<()> {
    use crate::note_widgets::HeadingLink;
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let dir = tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let book = first(&mut engine);
    let note = run(
        &mut engine,
        json!({
            "op":"saveNote","bookId":book,"title":"Projekt","body":"## Żółty plan","emoji":"","media":[]
        }),
    );
    let target: String = serde_json::from_value(note["createdId"].clone())?;
    let link = HeadingLink {
        note_id: target,
        occurrence: 0,
        heading: "Żółty plan | 50%".into(),
    };
    let card = json!({"id":"card","text":"Sprawdź plan","links":[link],"canvasId":"canvas"});
    let board = json!({"columns":[{"id":"todo","title":"Do zrobienia","cards":[card]}]});
    let scene = STANDARD.encode(br#"{"version":1,"paper":"blank","elements":[],"files":{}}"#);
    let media = json!([
        {"id":"board","kind":"kanban","title":"Kanban","text":board.to_string(),"files":[]},
        {"id":"canvas","kind":"sheet","title":"Canvas","files":[
            {"mime":"application/vnd.notatnik.sheet+json","data":scene},
            {"mime":"image/jpeg","page":0,"data":STANDARD.encode([0xff,0xd8,0xff,0xd9])}
        ]}
    ]);
    let body = format!("Patrz {}\n!{{board}}", link.markup());
    let saved = run(
        &mut engine,
        json!({
            "op":"saveNote","bookId":book,"title":"Tablica","body":body,"emoji":"","media":media
        }),
    );
    let id = saved["createdId"].clone();
    drop(engine);
    let mut engine = Engine::open(dir.path())?;
    let notes = snapshot(&mut engine)["notes"].clone();
    let note = notes
        .as_array()
        .unwrap()
        .iter()
        .find(|note| note["id"] == id)
        .unwrap();
    assert_eq!(note["body"], body);
    assert_eq!(note["media"], media);
    let (decoded, _) = HeadingLink::from_prefix(body.strip_prefix("Patrz ").unwrap()).unwrap();
    assert_eq!(decoded, link);
    Ok(())
}

#[test]
fn typed_table_media_round_trips_and_rejects_invalid_cells() -> Result<()> {
    use crate::note_table::Table;

    let dir = tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let book = first(&mut engine);
    let mut table = json!({
        "columns": [
            {"id":"topic","title":"Temat","kind":"text"},
            {"id":"section","title":"Dział","kind":"select","options":["Geometria"]},
            {"id":"progress","title":"Nauka","kind":"status","options":["W toku"]},
            {"id":"date","title":"Sprawdzian","kind":"date"},
            {"id":"review","title":"Powtórka","kind":"checkbox"}
        ],
        "rows": [{
            "id":"lesson",
            "cells":{"topic":"Wielokąty","section":"Geometria","progress":"W toku","date":"2028-02-29","review":"true"}
        }]
    });
    let body = "Plan nauki\n!{table}\nNotatki z lekcji";
    let media =
        json!([{"id":"table","kind":"table","title":"Lekcje","text":table.to_string(),"files":[]}]);
    let mut command = json!({
        "op":"saveNote","bookId":book,"title":"Matematyka","body":body,"emoji":"","media":media
    });
    let saved = run(&mut engine, command.clone());
    let id = saved["createdId"].clone();

    table["rows"][0]["cells"]["date"] = json!("2027-02-29");
    command["media"][0]["text"] = json!(table.to_string());
    assert!(engine.execute(command.clone()).is_err());
    table["rows"][0]["cells"]["date"] = json!("2028-02-29");
    table["rows"][0]["cells"]["missing"] = json!("orphan");
    command["media"][0]["text"] = json!(table.to_string());
    assert!(engine.execute(command).is_err());

    drop(engine);
    let mut engine = Engine::open(dir.path())?;
    let snapshot = snapshot(&mut engine);
    let note = snapshot["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|note| note["id"] == id)
        .unwrap();
    assert_eq!(note["body"], body);
    assert_eq!(note["media"], media);

    let mut table = Table::parse(note["media"][0]["text"].as_str().unwrap()).unwrap();
    table.remove_column("review");
    table.set_cell("lesson", "progress", String::new());
    assert!(table.valid());
    assert!(!table.rows[0].cells.contains_key("review"));
    assert!(!table.rows[0].cells.contains_key("progress"));
    Ok(())
}

#[test]
fn link_search_uses_the_draft_and_stays_in_its_notebook() -> Result<()> {
    let dir = tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let book = first(&mut engine);
    let source = add(&mut engine, &book, "stara wersja");
    let target = add(&mut engine, &book, "zwykły akapit\nŁódź i zadania");
    let other = run(
        &mut engine,
        json!({"op":"createBook","name":"Inny","color":"#5b83cd"}),
    )["createdId"]
        .clone();
    add(&mut engine, &other, "Łódź i zadania");

    let mut request = json!({
        "op": "search", "query": "lodz", "bookId": book,
        "linkDraft": {"id":source["id"], "title":"Szkic", "body":"Łódź w szkicu"}
    });
    let results = run(&mut engine, request.clone());
    let hits = results.as_array().unwrap();
    assert_eq!(hits.len(), 2);
    assert!(
        hits.iter()
            .any(|hit| hit["id"] == target["id"] && hit["line"] == 2)
    );
    assert!(
        hits.iter()
            .any(|hit| hit["id"] == source["id"] && hit["line"] == 1)
    );

    request["query"] = json!("stara wersja");
    assert_eq!(run(&mut engine, request.clone()), json!([]));
    request.as_object_mut().unwrap().remove("bookId");
    assert!(engine.execute(request).is_err());
    Ok(())
}

#[test]
fn flashcard_deck_round_trips_as_note_media() -> Result<()> {
    let dir = tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let book = first(&mut engine);
    let card =
        json!({"id":"first", "front":"Jak jest «źródło» po angielsku?", "back":"Source\n/soʊrs/"});
    let deck = json!({"tone":"mint", "cards":[card]});
    let body = "Słownictwo\n!{deck}";
    let media =
        json!([{"id":"deck","kind":"flashcards","title":"","text":deck.to_string(),"files":[]}]);
    let command = json!({
        "op":"saveNote","bookId":book,"title":"Angielski","body":body,"emoji":"","media":media
    });
    let id = run(&mut engine, command.clone())["createdId"].clone();

    for invalid in [
        json!({"tone":"rainbow","cards":[]}),
        json!({"tone":"mint","cards":[card, card]}),
        json!({"tone":"mint","cards":[{"id":"first","front":"Pytanie","back":" \n "}]}),
        json!({"tone":"mint","cards":[{"id":"first","front":"ą".repeat(513),"back":"Odpowiedź"}]}),
    ] {
        let mut rejected = command.clone();
        rejected["media"][0]["text"] = json!(invalid.to_string());
        assert!(engine.execute(rejected).is_err());
    }

    drop(engine);
    let mut engine = Engine::open(dir.path())?;
    let snapshot = snapshot(&mut engine);
    let note = snapshot["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|note| note["id"] == id)
        .unwrap();
    assert_eq!(note["body"], body);
    assert_eq!(note["media"], media);
    Ok(())
}

#[test]
fn routine_checks_survive_rename_and_reload() -> Result<()> {
    let dir = tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let snapshot = run(
        &mut engine,
        json!({
            "op":"saveRoutine", "title":"Poranek", "day":"2028-02-28",
            "items":[{"label":"Woda"},{"label":"Spacer"}]
        }),
    );
    let routine = &snapshot["routines"][0];
    let id = &routine["id"];
    let water = &routine["items"][0]["id"];
    let walk = &routine["items"][1]["id"];
    for item in [water, walk] {
        run(
            &mut engine,
            json!({
                "op":"checkRoutine", "id":id, "itemId":item, "day":"2028-02-28", "checked":true
            }),
        );
    }
    run(
        &mut engine,
        json!({
            "op":"saveRoutine", "id":id, "title":"Po przebudzeniu", "day":"2028-02-29",
            "items":[{"id":water,"label":"Szklanka wody"},{"label":"Czytanie"}]
        }),
    );
    drop(engine);
    let mut engine = Engine::open(dir.path())?;
    let result = run(&mut engine, json!({"op":"snapshot"}));
    let saved = &result["routines"][0];
    assert_eq!(saved["title"], "Po przebudzeniu");
    assert_eq!(saved["items"][0]["id"], *water);
    assert_eq!(saved["items"][1]["since"], "2028-02-29");
    assert_eq!(saved["items"][2]["archivedOn"], "2028-02-29");
    assert_eq!(saved["checks"]["2028-02-28"].as_array().unwrap().len(), 2);
    assert!(saved["checks"]["2028-02-29"].is_null());
    assert!(
        engine
            .execute(json!({
                "op":"checkRoutine", "id":id, "itemId":walk, "day":"2028-02-29", "checked":true
            }))
            .is_err()
    );
    let saved = run(
        &mut engine,
        json!({
            "op":"checkRoutine", "id":id, "itemId":water, "day":"2028-02-28", "checked":false
        }),
    );
    assert_eq!(saved["routines"][0]["checks"]["2028-02-28"], json!([walk]));
    Ok(())
}

#[test]
fn quick_note_moves_atomically_and_syncs_with_its_notebook() -> Result<()> {
    let host_dir = tempdir()?;
    let peer_dir = tempdir()?;
    let mut host = Engine::open(host_dir.path())?;
    let mut peer = Engine::open(peer_dir.path())?;
    let book = first(&mut host);
    let target = add(&mut host, &book, "Oryginał");
    listen(&mut host, &book);
    let code = invite(&mut host, &book, false);
    let peer_book = run(&mut peer, json!({"op":"join","invite":code}))["createdId"].clone();
    let result = run(
        &mut peer,
        json!({
            "op":"captureQuickNote","bookId":peer_book,"text":"Unikalna myśl @{2028-03-01}",
            "audio":{"id":"voice-inbox","kind":"audio","title":"Głosówka","files":[{"mime":"audio/mpeg","data":"AAAA"}]}
        }),
    );
    assert_eq!(result["quickBook"], peer_book);
    let capture = result["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == result["createdId"])
        .unwrap();
    assert_eq!(capture["inbox"], true);
    run(&mut peer, json!({"op":"sync","bookId":peer_book}));
    assert_eq!(
        run(&mut host, json!({"op":"search","query":"Unikalna myśl"})),
        json!([])
    );
    assert_eq!(
        run(&mut host, json!({"op":"upcoming","day":"2028-02-28"})),
        json!([])
    );

    let mut file = json!({
        "op":"fileQuickNote", "id":capture["id"], "revision":capture["revision"],
        "targetId":target["id"], "targetRevision":Id::nil()
    });
    assert!(host.execute(file.clone()).is_err());
    assert!(
        snapshot(&mut host)["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == capture["id"])
    );
    file["targetRevision"] = target["revision"].clone();
    run(&mut host, file.clone());
    assert!(host.execute(file).is_err());
    let received = run(&mut peer, json!({"op":"sync","bookId":peer_book}));
    let rows = received["notes"].as_array().unwrap();
    assert!(!rows.iter().any(|row| row["id"] == capture["id"]));
    let note = rows.iter().find(|row| row["id"] == target["id"]).unwrap();
    assert_eq!(
        note["body"],
        "Oryginał\n\nUnikalna myśl @{2028-03-01}\n\n!{voice-inbox}"
    );
    assert_eq!(note["media"][0]["id"], "voice-inbox");
    let upcoming = run(&mut peer, json!({"op":"upcoming","day":"2028-02-28"}));
    assert_eq!(upcoming[0]["id"], target["id"]);
    assert_eq!(upcoming[0]["date"], "2028-03-01");
    Ok(())
}

#[test]
fn inbox_files_into_one_stash_and_syncs_its_archive() -> Result<()> {
    use crate::note_widgets::{Stash, StashItem};

    let host_dir = tempdir()?;
    let peer_dir = tempdir()?;
    let mut host = Engine::open(host_dir.path())?;
    let mut peer = Engine::open(peer_dir.path())?;
    let book = first(&mut host);
    let body = "Otwarcie\n!{first-stash}\nMiędzy\n\t!{second-stash}\nKoniec";
    let mut first_stash = Stash {
        items: vec![StashItem {
            id: Id::new_v4(),
            text: "Dodana bezpośrednio".into(),
            created_at: 1,
            attachments: vec![],
            archived: false,
        }],
    };
    let saved = run(
        &mut host,
        json!({
            "op":"saveNote", "bookId":book, "title":"Plan", "emoji":"", "body":body,
            "media":[
                {"id":"first-stash","kind":"stash","title":"Stash","files":[],"text":serde_json::to_string(&first_stash)?},
                {"id":"second-stash","kind":"stash","title":"Stash 2","files":[],"text":"{\"items\":[]}"},
                {"id":"unplaced","kind":"stash","title":"Unplaced","files":[],"text":"{\"items\":[]}"}
            ]
        }),
    );
    let target = &saved["notes"][0];
    let capture = run(
        &mut host,
        json!({
            "op":"captureQuickNote","bookId":book,"text":"Dwa pomysły\nDruga linia",
            "audio":{"id":"stash-voice","kind":"audio","title":"Głosówka","files":[{"mime":"audio/mpeg","data":"AAAA"}]}
        }),
    );
    let capture_id = &capture["createdId"];
    let quick = capture["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == *capture_id)
        .unwrap();
    let mut command = json!({
        "op":"fileQuickNote","id":capture_id,"revision":quick["revision"],
        "targetId":target["id"],"targetRevision":target["revision"],"stashId":"unplaced"
    });
    assert!(host.execute(command.clone()).is_err());
    command["stashId"] = json!("second-stash");
    let moved = run(&mut host, command.clone());
    assert!(host.execute(command).is_err());
    let rows = moved["notes"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    let destination = &rows[0];
    assert_eq!(destination["body"], body);
    assert_eq!(
        destination["media"][0]["text"],
        serde_json::to_string(&first_stash)?
    );
    let mut second_stash = Stash::parse(destination["media"][1]["text"].as_str().unwrap()).unwrap();
    assert_eq!(second_stash.items.len(), 1);
    let item = &second_stash.items[0];
    assert_eq!(json!(item.id), *capture_id);
    assert_eq!(item.text, "Dwa pomysły\nDruga linia");
    assert_eq!(item.attachments, ["stash-voice"]);
    assert!(!item.archived);
    assert_eq!(destination["media"][3]["files"][0]["data"], "AAAA");

    first_stash.items[0].archived = true;
    second_stash.items[0].archived = true;
    let mut media = destination["media"].clone();
    media[0]["text"] = json!(serde_json::to_string(&first_stash)?);
    media[1]["text"] = json!(serde_json::to_string(&second_stash)?);
    run(
        &mut host,
        json!({
            "op":"saveNote","bookId":book,"id":destination["id"],"revision":destination["revision"],
            "title":"Plan","emoji":"","body":body,"media":media
        }),
    );
    listen(&mut host, &book);
    let code = invite(&mut host, &book, false);
    let received = run(&mut peer, json!({"op":"join","invite":code}));
    assert_eq!(received["notes"][0]["media"], media);
    Ok(())
}

#[test]
fn routine_widget_checks_update_its_note_and_follow_notebook_access() -> Result<()> {
    let host_dir = tempdir()?;
    let peer_dir = tempdir()?;
    let mut host = Engine::open(host_dir.path())?;
    let mut peer = Engine::open(peer_dir.path())?;
    let book = first(&mut host);
    let routine = run(
        &mut host,
        json!({
            "op":"previewRoutine", "title":"Poranek", "day":"2028-02-28",
            "items":[{"label":"Spacer"},{"label":"Woda"}]
        }),
    );
    assert_eq!(snapshot(&mut host)["routines"], json!([]));
    let state = run(
        &mut host,
        json!({
            "op":"saveNote", "bookId":book, "title":"Plan", "emoji":"",
            "body":"Przed pracą\n\t!{poranek}", "media":[{
                "id":"poranek","title":routine["title"],"kind":"routine","files":[],"text":routine.to_string()
            }]
        }),
    );
    let note = &state["notes"][0];
    let check = json!({
        "op":"checkRoutine", "id":routine["id"], "itemId":routine["items"][0]["id"],
        "noteId":note["id"],"mediaId":"poranek","day":"2028-02-28","checked":true
    });
    let updated = run(&mut host, check.clone());
    let updated_note = &updated["notes"][0];
    assert_eq!(updated_note["body"], note["body"]);
    assert_ne!(updated_note["revision"], note["revision"]);
    let saved: Value = serde_json::from_str(updated_note["media"][0]["text"].as_str().unwrap())?;
    assert_eq!(
        saved["checks"]["2028-02-28"],
        json!([routine["items"][0]["id"]])
    );

    listen(&mut host, &book);
    let code = invite(&mut host, &book, true);
    let peer_state = run(&mut peer, json!({"op":"join","invite":code}));
    assert_eq!(peer_state["notes"][0]["media"], updated_note["media"]);
    assert!(peer.execute(check.clone()).is_err());

    run(
        &mut host,
        json!({"op":"unlock","bookId":book,"password":"rutyny tylko dla mnie"}),
    );
    run(
        &mut host,
        json!({
            "op":"protect","id":note["id"],"revision":updated_note["revision"],"hidden":true
        }),
    );
    run(&mut host, json!({"op":"lock"}));
    assert_eq!(snapshot(&mut host)["notes"], json!([]));
    assert!(host.execute(check).is_err());
    Ok(())
}

#[test]
fn table_form_appends_to_the_linked_note_and_validates_the_latest_schema() -> Result<()> {
    let dir = tempdir()?;
    let mut engine = Engine::open(dir.path())?;
    let book = first(&mut engine);
    let table = json!({
        "columns": [
            {"id":"day","title":"Date","kind":"date"},
            {"id":"mood","title":"Mood","kind":"rating"},
            {"id":"status","title":"Status","kind":"status","options":["Rested"]},
            {"id":"cost","title":"Cost","kind":"number","summary":"sum"}
        ],
        "rows": []
    });
    let target = run(&mut engine, json!({
        "op":"saveNote","bookId":book,"title":"Mood data","body":"Private journal data\n!{mood-table}","emoji":"",
        "media":[{"id":"mood-table","kind":"table","title":"Mood log","text":table.to_string(),"files":[]}]
    }))["createdId"].clone();
    let form = json!({
        "table":"mood-table","description":"How was your day?","button":"Log mood","accent":"purple",
        "fields":[{"column":"mood","label":"How do you feel?","required":true},{"column":"day","today":true},{"column":"status"},{"column":"cost"}]
    });
    let source = run(&mut engine, json!({
        "op":"saveNote","bookId":book,"title":"Journal","body":"!{mood-form}","emoji":"",
        "media":[{"id":"mood-form","kind":"form","title":"Mood check-in","text":form.to_string(),"files":[]}]
    }))["createdId"].clone();
    let response = json!({"op":"submitTableForm","bookId":book,"sourceNoteId":source,"targetNoteId":target,"form":form,
        "row":{"id":"first-response","cells":{"mood":"2.5","day":"2028-02-29","status":"Rested","cost":"-12.50"}}});
    let saved = run(&mut engine, response.clone());
    let saved_target = saved["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|note| note["id"] == target)
        .unwrap();
    let retry = run(&mut engine, response.clone());
    let retry_target = retry["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|note| note["id"] == target)
        .unwrap();
    assert_eq!(saved_target["revision"], retry_target["revision"]);
    assert_eq!(retry_target["body"], "Private journal data\n!{mood-table}");
    let mut stored =
        crate::note_table::Table::parse(retry_target["media"][0]["text"].as_str().unwrap())
            .unwrap();
    assert_eq!(stored.rows.len(), 1);
    assert_eq!(stored.rows[0].cells["mood"], "2.5");
    assert_eq!(stored.rows[0].cells["cost"], "-12.50");
    let cost_summary = stored
        .columns
        .iter()
        .find(|column| column.id == "cost")
        .unwrap();
    assert_eq!(
        cost_summary
            .summary
            .unwrap()
            .calculate(cost_summary, &stored.rows)
            .as_deref(),
        Some("-12.50")
    );
    let kind = crate::note_table::Kind::Number;
    let input = kind.normalize_input(" 12345678901234567890,50 ");
    stored.set_cell("first-response", "cost", input.into_owned());
    assert_eq!(stored.rows[0].cells["cost"], "12345678901234567890.50");
    stored.set_cell("first-response", "cost", "0".into());
    stored.set_cell("first-response", "cost", "1.2.3".into());
    assert_eq!(stored.rows[0].cells["cost"], "0");
    let mut cost = stored
        .columns
        .iter()
        .find(|column| column.id == "cost")
        .unwrap()
        .clone();
    cost.kind = crate::note_table::Kind::Text;
    assert!(stored.replace_column(cost.clone()));
    stored.set_cell("first-response", "cost", "15,25".into());
    cost.kind = kind;
    assert!(stored.replace_column(cost.clone()));
    assert_eq!(stored.rows[0].cells["cost"], "15.25");
    cost.kind = crate::note_table::Kind::Text;
    assert!(stored.replace_column(cost.clone()));
    stored.set_cell("first-response", "cost", "unpaid".into());
    cost.kind = kind;
    assert!(!stored.replace_column(cost));
    assert_eq!(stored.rows[0].cells["cost"], "unpaid");

    let mut rejected = response.clone();
    rejected["row"]["id"] = json!("next-response");
    for (column, bad) in [
        ("mood", "2.25"),
        ("day", "2027-02-29"),
        ("status", "Removed option"),
        ("cost", "not a number"),
        ("cost", "12,5"),
    ] {
        let mut invalid = rejected.clone();
        invalid["row"]["cells"][column] = json!(bad);
        assert!(engine.execute(invalid).is_err());
    }
    rejected["row"]["cells"]
        .as_object_mut()
        .unwrap()
        .remove("mood");
    assert!(engine.execute(rejected).is_err());
    let other_book = run(
        &mut engine,
        json!({"op":"createBook","name":"Other","color":"#5b83cd"}),
    )["createdId"]
        .clone();
    let mut wrong_book = response;
    wrong_book["bookId"] = other_book;
    assert!(engine.execute(wrong_book).is_err());
    Ok(())
}

#[test]
fn table_summaries_keep_decimal_precision_and_use_only_the_given_rows() {
    use crate::note_table::{Kind, Summary, Table};

    let mut table = Table::parse(
        &json!({
            "columns": [
                {"id":"cost","title":"Cost","kind":"number","summary":"sum"},
                {"id":"mood","title":"Mood","kind":"rating","summary":"average"}
            ],
            "rows": [
                {"id":"first","cells":{"cost":"9007199254740993.10","mood":"2.5"}},
                {"id":"second","cells":{"cost":"-9007199254740993.09","mood":"4"}},
                {"id":"blank","cells":{}},
                {"id":"zero","cells":{"cost":"0"}}
            ]
        })
        .to_string(),
    )
    .unwrap();

    let cost = &table.columns[0];
    let mood = &table.columns[1];
    assert_eq!(
        Summary::Sum.calculate(cost, &table.rows).as_deref(),
        Some("0.01")
    );
    assert_eq!(
        Summary::Count.calculate(cost, &table.rows).as_deref(),
        Some("3")
    );
    assert_eq!(
        Summary::Min.calculate(cost, &table.rows).as_deref(),
        Some("-9007199254740993.09")
    );
    assert_eq!(
        Summary::Max.calculate(cost, &table.rows).as_deref(),
        Some("9007199254740993.10")
    );
    assert_eq!(
        Summary::Sum.calculate(cost, &table.rows[..1]).as_deref(),
        Some("9007199254740993.10")
    );
    assert_eq!(
        Summary::Average.calculate(mood, &table.rows).as_deref(),
        Some("3.25")
    );
    assert_eq!(Summary::Average.calculate(mood, &table.rows[2..]), None);
    assert_eq!(
        Summary::Count.calculate(mood, &table.rows[2..]).as_deref(),
        Some("0")
    );
    let mut renamed = cost.clone();
    renamed.title = "Expenses".into();
    renamed.summary = None;
    assert!(table.replace_column(renamed.clone()));
    assert_eq!(table.columns[0].summary, Some(Summary::Sum));
    renamed.kind = Kind::Text;
    assert!(table.replace_column(renamed));
    assert_eq!(table.columns[0].summary, None);
}
