# Zalo (Tools)

Zalo PC keeps everything in the user profile on the Windows drive, and a few years
of chats easily reach tens of GB there. The Zalo view shows where that space is,
moves Zalo's folders to another drive with a link left behind (and back), and
cleans what Zalo downloads or rebuilds by itself through the Clean pipeline.

Code:

- `crates/nfd-apps/src/zalo.rs`: detection, the breakdown, the move plan and its
  checks (tests in `zalo/tests.rs`).
- `crates/nfd-apps/src/relocate.rs`: the generic move engine (copy, verify, switch,
  journal, recovery; tests in `relocate/tests.rs`).
- `crates/nfd-platform/src/junction.rs`: creating and reading NTFS junctions.
- `apps/nanofreedisk/src-tauri/src/commands/zalo.rs`: the commands and progress events.
- `apps/nanofreedisk/src/lib/zalo/` and `views/Zalo.svelte`: the view; `zalo/mock.ts`
  is the browser stand-in for `pnpm dev`.
- Cleaning reuses the `zalo.*` rules of `rules/chat-apps.toml` through `clean.scan`
  and `clean.run`, so the SafetyGate, the quarantine and Cleanup history apply as in
  Junk files.

## The folders

| Kind (`id`) | Path | What is inside |
|---|---|---|
| `data` | `%APPDATA%\ZaloData` | Messages (`Database`, `databases`), the search index (`ftsm_*`), sign-in data, Chromium caches, logs |
| `downloads` | `%LOCALAPPDATA%\ZaloPC` | Per account: `ZaloDownloads` (video, picture, file, voice), media data, thumbnails, stickers, update packages |
| `app` | `%LOCALAPPDATA%\Programs\Zalo` | The installed app, `Zalo-<version>` folders (older ones left after updates) |
| `updater` | `%LOCALAPPDATA%\zalo-updater` | The installer of the next update |

`Documents\Zalo Received Files` (or the OneDrive Documents folder) is shown with
its size only. It holds the files the user chose to save, so it is never moved or
cleaned; the page says where to change it in Zalo's settings.

Each folder is measured without following links (`fsinfo`), split into parts by
name (`data_part`, `download_part`), and given a placement:

- `local`: a real folder. It can be moved when it holds no link of its own.
- `linked`: a junction or symbolic link to a real folder elsewhere. It is shown as
  "Moved to E:" with its size measured at the target. This is also what a folder
  moved by hand looks like (`mklink /D` or `/J`): it is never moved again, and it can
  be moved back like one the app moved.
- `broken`: a link whose target is missing (an unplugged drive). Nothing is offered.
- `missing`: not there; the folder is left out.

On macOS the view shows the paths that exist; moving is Windows only (`canMove`).

## Moving a folder

`<dest>` is a folder the user picks, by default `<drive>\NANOFreeDisk\Zalo`. Each
folder goes to `<dest>\<its own name>` (`ZaloData`, `ZaloPC`, `Zalo`,
`zalo-updater`). Keeping the name matters: the rule matcher follows a link whose
name equals its target's folder name, so the `zalo.*` cleaning rules keep working
after a move.

### Checks (`plan_out`, run again right before acting)

A blocker stops the move, a warning needs an explicit yes:

- Zalo is not running (`Zalo*.exe`, or any process whose image is inside one of the
  four folders).
- The destination is an absolute path on a known local drive that is not the drive
  of the folder; network and unknown drives are refused, FAT32 is refused (files over
  4 GB), removable drives are a warning ("Zalo opens with no chats while it is
  unplugged").
- Not inside Windows, not inside one of Zalo's folders.
- The folder is a real folder (not already a link) with no link inside.
- `<dest>\<name>` does not exist or is an empty folder.
- Free space on the destination: the bytes plus 5 % plus 512 MB.

### Steps (`relocate::move_out`)

1. **Journal**: `app_local\relocate\zalo-<id>.json` is written (temp file, fsync,
   rename) with the link, the target and the step.
2. **Copy** every file to the target (CopyFileEx through `fs::copy`), directories
   first, timestamps kept best effort. Cancel is checked between files.
3. **Verify**: every file's size and BLAKE3 hash match the original, and the copy
   has no extra entry. A mismatch deletes the copy and keeps the original.
4. **Switch**: the original is renamed to `<name>.nfd-moving` (same folder, one
   rename), a junction is created at the old path pointing to the target, and the
   junction is read back and must resolve to the target.
5. **Cleanup**: `<name>.nfd-moving` is deleted for good, then the journal.

Any failure before step 5 undoes what was done: the junction is removed, the
original renamed back, and only when the original is back as a real folder the copy
is deleted. Cancel goes the same way. Moving back (`move_back`) mirrors this: copy
the link's target to `<name>.nfd-moving-back` next to the link, verify, remove the
link, rename the copy into place, then delete the old target.

The one permanent delete is the original after a verified copy is in place. A
Recycle Bin or quarantine copy on the same drive would free nothing, which is the
whole point of the move. Everything else NANOFreeDisk removes still goes through
the quarantine.

### Recovery

If the app or the PC stops during a move, the journal stays. Opening the Zalo view
and starting any move first run `recover_all`, which decides from the journal's
step and what is on disk:

- the original is still a real folder and no staging exists: drop the copy
  (rolled back);
- the junction is in place and points to the target: delete the staging folder
  (finished);
- the link is gone and the staging folder exists: rename it back (rolled back), or
  for a move back rename it into place (finished);
- anything else (both a real folder and a copy, paths that overlap): nothing is
  touched, both copies are kept and the page asks the user to check them.

Every move, recovery and refusal is written to the audit log (`zalo\t…` lines).

## Cleaning

The page lists the `zalo.*` rules of the last Clean scan that have something to
clean. Safe rules (cache, thumbnails, logs, installed update packages, older app
versions) are ticked; Caution (`zalo.viewed-media`: photos and videos opened in
chats, which Zalo does not keep forever on its servers) is never ticked; protected
rules (messages, received files, stickers) are shown as kept. **Clean** calls the
same `runClean` as Junk files, so items go to the quarantine and show up in
Cleanup history.

## How other tools do it

Moving an app folder and leaving a junction is an old trick. Steam Mover,
FolderMove and SymMover (and the many guides doing it by hand with `robocopy` and
`mklink /J`) all follow the same shape: copy or move, then create the link. As far
as their descriptions go, none hashes the copy before deleting the original, none
keeps a journal to finish or undo a move cut short, and most do not check that the
app is closed. Those three points are what this implementation adds; the rest
(junctions rather than symbolic links, so no administrator rights or Developer Mode
are needed, and the same folder name at the destination) is the common approach.

## Known limits

- Recovery runs when the Zalo view opens or a move starts, not at app start.
- Between the rename and the junction there is a moment (milliseconds) where the old
  path does not exist; Zalo is closed then, and recovery covers a crash in it.
- Zalo started during the copy would change files; verification catches that and
  the move is undone.
- Folder permissions (ACLs) are not copied; the target inherits its parent's.
- Cancel is checked between files, so a single very large file finishes copying
  first.
- Moving back is offered for any link with a real, non-root target, including links
  the user made by hand.
