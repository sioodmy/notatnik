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
    run(e, json!({"op":"invite","bookId":book,"readOnly":ro}))["invite"].clone()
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
    listen(&mut owner, &b);
    let rw = invite(&mut owner, &b, false);
    let ro = invite(&mut owner, &b, true);
    let paired = run(&mut phone, json!({"op":"join","invite":rw}));
    let reader = run(&mut guest, json!({"op":"join","invite":ro}));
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
fn three_writers_merge_offline_then_resolve_overlapping_edits() -> Result<()> {
    let (a, b, c) = (tempdir()?, tempdir()?, tempdir()?);
    let mut host = Engine::open(a.path())?;
    let mut phone = Engine::open(b.path())?;
    let mut tablet = Engine::open(c.path())?;
    let book = first(&mut host);
    let note = add(&mut host, &book, "a\nb\nc");
    listen(&mut host, &book);
    let invite = invite(&mut host, &book, false);
    let p = run(&mut phone, json!({"op":"join","invite":invite}));
    let t = run(&mut tablet, json!({"op":"join","invite":invite}));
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
