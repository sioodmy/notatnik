# Local client API (v1)

Desktop uses `notatnik-core` (`../core`, Rust crate `notatnik_core`).
`Engine::open(dir: impl AsRef<Path>) -> anyhow::Result<Engine>` accepts an app-private
data directory. `engine.execute(command: serde_json::Value) -> anyhow::Result<serde_json::Value>`
is a **mutable** method. Keep one engine on a serial worker, not the UI thread.
Use one directory per installation. Mobile has the same API via
`mobile/src/native.ts`: `export async function execute(command: Record<string, unknown>): Promise<any>`.
The native module owns the directory and rejects on errors. No cloud or separate server.

`{"op":"snapshot"}` returns the following. Dates and times are local ISO dates
or Unix milliseconds respectively. A new store has one empty notebook.
Books are in creation order, notes in manual order within each notebook. The
clients filter by `bookId` or sort descending by `modified` for All.
Only visible notes are present. No HTML or markdown URLs are executable.

```json
{
  "books":[{"id":"...","name":"Osobiste","color":"#5b83cd","unlocked":false,"protected":false,"connected":false,"readOnly":false}],
  "notes":[{"id":"...","bookId":"...","title":"...","emoji":"🌿","body":"- [ ] Water @{2027-04-14|2w}\n!{a}","modified":0,"revision":"...","hidden":false,
    "media":[{"id":"a","kind":"album","title":"...","files":[{"mime":"image/jpeg","data":"standard base64 without data URL prefix"}]}]}],
  "settings":{"language":"pl","theme":"light","sleepDays":30}
}
```

Plain-text body: Markdown `**bold**`, `*italic*`, `~~strike~~`, `## Heading`,
`- bullet`, `- [ ] todo`, `- [x] done`. Inline `@{YYYY-MM-DD}` or
`@{YYYY-MM-DD|3d}` / `2w` / `1m` (1–365). Web links use `@^<web|URL>` /
`@^<web-chip|URL>`. RSS/Atom/JSON Feed embeds use `@^<feed|URL>` /
`@^<feed-chip|URL>` (only the validated feed URL and expanded/collapsed state
are stored; fetched feed/article content and images are cached per device,
never in notes, sync, backups or exports). A standalone `!{id}` line
references a media block. Each block is `{id,kind:"album"|"audio",title,files}`.
Use unique alphanumeric IDs or UUIDs. Audio has one file. JPEG, PNG, WebP, GIF,
HEIC, AAC, MP4/M4A, WAV, WebM, Ogg, MP3. 24 MiB max total decoded files per notebook.
Never log the command, secret, invite, backup or results. Foreground inactivity
and app background should close private views and `lock`.

Audio blocks can carry `peaks`, up to 64 unsigned bytes describing the recorded
amplitude. Note snapshots expose `lastMediaUse` in Unix milliseconds. Use the
later of that timestamp and `modified` to show inactive media. Playback history
is device-local.

All commands are flat objects with string `op`. Mutations return the new
snapshot, with `createdId` for createBook, a new saveNote, and join. Exceptions
are listed below. Errors throw; retain unsaved edits and show an actionable error.

| op | additional fields | notes |
|---|---|---|
| createBook | name, color | color is #rrggbb |
| renameBook | bookId, name, color | |
| saveNote | bookId, title, emoji, body, media; **id, revision** for update only | preserve media, hidden status. New notes append. |
| resolveConflict | id, revision, originalRevision, keepVariant | Compare the variant identified by id with its conflictOf note. Both revisions must still match. |
| deleteNote | id, revision | |
| move | id, direction: -1 or 1 | one step in its notebook |
| unlock | bookId, password | first call sets the password if no vault exists; minimum 8 characters or 6-digit PIN |
| lock | optional bookId | all if omitted |
| protect | id, revision, hidden: boolean | must unlock that book first |
| settings | language: pl/en, theme: variant ID from the [theme catalog](../core/themes/catalog.json), sleepDays: 0/7/14/30/90 | send all three |
| touchMedia | mediaId, optional noteId | records local playback/opening for disk compression, returns `null`. Clients supply noteId to distinguish imported copies. |
| search | query, optional bookId | returns up to 200 `{id,line,text}`; line 0=title, 1=first body line. `re:` enables regex |
| calendar | month: YYYY-MM | one `{id,line,text,date,column,length}` per occurrence. Column and length locate inline tags in UTF-16 code units. Kanban occurrences point to the board's media line with zero column and length, and include the card excerpt in `text`. |
| export | none | returns `{json:string}` all books, media, settings, encrypted private notes; no pairing keys |
| import | json: string | imports as additional books |
| addresses | none | returns an array of local LAN/Tailscale IP:port strings |
| connect | bookId, address | listen on an explicit local address e.g. `192.168.1.10:43797` |
| invite | bookId, readOnly: boolean | returns `{invite:string}` for this book on another device; treat as secret |
| join | invite | pair directly with the issuing app, both devices online |
| sync | bookId | exchange changes on a joined device or restart listening on the inviting device |
| disconnect | bookId | forget local pairing, keep local data; on issuer revokes both invites |

The inviting peer has `address` (the local bind address) and `listening` in
its book snapshot. A joined peer has `address: null` and `connected: true`.
`connected` means paired, not currently online. Calling `sync` on the
inviting peer retries its listener; joined peers initiate the transfers.
Reopening restores listeners where the interface is still present.
No LAN addresses, sharing capabilities or playback history are exported.

Sharing grants access to the notebook, not the vault password. Use a separate
strong password for hidden notes. A previously shared plaintext note cannot be
recalled from a recipient's backups. The desktop and mobile clients must not
send passwords, plaintext, or media to any network endpoint themselves.


Open editors in shared notebooks periodically save and exchange edits. Supplying
the editor's original content as `base` and its privacy as `wasHidden` on
`saveNote` permits a stale draft to merge against the current revision.
Overlapping changes produce a variant with `conflictOf` pointing to the
original. Private variants remain encrypted and require unlocking to compare.

Clients may send `snapshotBase: null` to start an incremental snapshot session,
then pass the last `snapshotToken` with subsequent commands. Numeric note rows
reference positions in that exact snapshot. A stale token produces complete
rows. With `inheritMedia: true`, an existing note reuses the attachment list
at the specified revision. A stale save returns `{"needsMedia":true}` without
writing. Retry with the full draft and base to reconcile it. A numeric
`media` field references the earlier row's attachments. Clear the token when
redacting a cached snapshot. Album files can include a base64 JPEG `preview`
of up to 24 KiB, included in the notebook's media quota.
