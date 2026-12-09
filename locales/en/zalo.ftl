# Zalo view: how much space Zalo takes and where, moving its folders to another
# drive behind a link (and back), and cleaning what Zalo rebuilds (docs/ZALO.md).

nav-zalo = Zalo
tools-when-zalo = Zalo fills the Windows drive with chats, photos and videos. See where it goes, move it to another drive, clean what it downloads again.

zl-title = Zalo
zl-intro = Zalo keeps your chats, the photos and videos you open, and the app itself in your user folder on the Windows drive. Here you can see each part, move it to another drive, or clean what Zalo can download or rebuild.
zl-refresh = Refresh
zl-refresh-hint = Measure Zalo's folders again.
zl-loading = Measuring Zalo's folders…
zl-error = Zalo's folders could not be read: { $error }
zl-retry = Try again
zl-not-found = Zalo is not installed for this user.
zl-not-found-hint = None of Zalo's folders were found in AppData. If you just installed Zalo, open it once and refresh.

zl-running = { $names } is running. Quit Zalo from its icon near the clock before moving or cleaning.
zl-running-recheck = I closed it
zl-attention = The last move of { $name } stopped halfway and could not be finished or undone automatically. Both copies are kept: { $link } and { $target }. Check them before moving this folder again.
zl-recovered-finished = The move of { $name } that was cut short is now finished.
zl-recovered-undone = The move of { $name } that was cut short was undone. Nothing was lost.
zl-recovered-attention = The move of { $name } that was cut short needs your attention. Both copies are kept.

zl-stat-total = Zalo in total
zl-stat-system = On { $drive }
zl-stat-elsewhere = On other drives
zl-stat-junk = Can be cleaned safely
zl-stat-junk-hint = Caches, logs and update files Zalo makes again by itself.

zl-folders-title = Where Zalo keeps its data
zl-pick-folder = Move { $name }
zl-on-drive = On { $drive }
zl-moved-to = Moved to { $drive }
zl-moved-hint = A { $kind } in the usual place points to { $target }, so Zalo still finds it.
zl-link-junction = junction
zl-link-symlink = symbolic link
zl-link-to = Data is in { $target }
zl-broken = Link broken
zl-broken-hint = The link points to { $target }, which is missing. Plug in that drive, or Zalo starts with no data here.
zl-has-links = This folder already contains links to other places, so it is not moved.
zl-at-least = at least
zl-reveal = Show in File Explorer

zl-folder-data = Chats and settings
zl-folder-data-hint = ZaloData: your messages, the search index, sign-in data and Zalo's caches.
zl-folder-downloads = Photos, videos and files
zl-folder-downloads-hint = ZaloPC: everything you opened in chats, plus stickers and update packages.
zl-folder-app = Zalo app
zl-folder-app-hint = Programs\Zalo: the installed program, often with older versions left beside it.
zl-folder-updater = Updater
zl-folder-updater-hint = zalo-updater: the installer Zalo downloads for its next update.

zl-received = Received files
zl-received-tag = Not moved or cleaned
zl-received-hint = { $count } files you saved from chats. NANOFreeDisk leaves this folder alone. To keep new ones on another drive, change the folder in Zalo's settings, under Files.

zl-part-chats = Messages
zl-part-search-index = Search index
zl-part-cache = Cache
zl-part-logs = Logs
zl-part-video = Videos
zl-part-picture = Photos
zl-part-file = Files
zl-part-voice = Voice messages
zl-part-resource = Media data
zl-part-thumbnails = Previews
zl-part-stickers = Stickers
zl-part-update = Update packages
zl-part-current-version = Current version
zl-part-old-versions = Older versions
zl-part-app-files = Launcher
zl-part-updater = Installer
zl-part-other = Other

zl-move-title = Move Zalo to another drive
zl-move-intro = Each folder is copied to the new drive and checked file by file. A link is then left in its old place, so Zalo opens as before and finds everything. The copy on the Windows drive is deleted only after the check passes. If anything goes wrong, the folder is put back as it was.
zl-move-only-windows = Moving Zalo's folders works on Windows only.
zl-nothing-movable = Every Zalo folder is already on another drive.
zl-drive = Drive
zl-drive-option = { $drive } { $label }, { $free } free
zl-drive-option-removable = { $drive } { $label }, { $free } free, removable
zl-drive-other = Another place
zl-dest = Folder
zl-dest-pick = Choose…
zl-dest-pick-title = Where should Zalo's folders go?
zl-dest-note = Each folder keeps its name, for example { $example }
zl-checking = Checking…
zl-removable-warn = { $drive } is a removable drive. While it is unplugged, Zalo opens with no chats and may set itself up again.
zl-removable-accept = I keep this drive plugged in
zl-ready = Ready: { $size } will go to { $dest }. About the same space comes back on { $drive }.
zl-move-button = Move { $size } to { $drive }
zl-confirm-title = Move Zalo's folders to { $drive }?
zl-confirm-body = { $size } will be copied and checked. Keep Zalo closed until this is done. Cancelling puts everything back.
zl-confirm-go = Move

zl-move-back = Back to { $drive }
zl-move-back-hint = Copy this folder from { $from } back to { $drive } and remove the link.
zl-back-confirm-title = Move { $name } back to { $drive }?
zl-back-confirm-body = { $size } will be copied from { $from } to { $drive } and checked. The copy on { $from } is deleted afterwards.
zl-back-confirm-go = Move back

zl-progress-title = Moving { $name } ({ $index } of { $count })
zl-progress-back-title = Moving { $name } back ({ $index } of { $count })
zl-progress-label = Move progress
zl-preparing = Getting ready…
zl-phase-copy = Copying
zl-phase-verify = Checking
zl-phase-switch = Switching to the new place
zl-phase-cleanup = Removing the old copy
zl-phase-rollback = Putting everything back
zl-keep-closed = Keep Zalo closed until the move is done.
zl-cancel = Cancel
zl-cancelling = Cancelling, putting everything back…

zl-move-done = { $size } moved to { $drive }.
zl-back-done = { $size } moved back to { $drive }.
zl-move-partial = Not every folder was moved. See the result below.
zl-move-blocked = Something changed since the check, so nothing was moved.
zl-busy = A move is already running.
zl-result-title = Last move
zl-outcome-ok = { $name }: { $size } moved.
zl-outcome-failed = { $name } was not moved: { $reason }
zl-outcome-leftover = A leftover could not be removed: { $path }

zl-issue-unsupported = Moving Zalo's folders works on Windows only.
zl-issue-nothing-picked = Tick at least one folder.
zl-issue-dest-not-absolute = Type a full folder path, such as D:\Zalo.
zl-issue-dest-unknown-drive = The drive of { $path } was not found.
zl-issue-dest-network = Network drives are not supported. Zalo would break whenever the network is down.
zl-issue-dest-unsupported-drive = This kind of drive is not supported. Pick a hard drive or SSD.
zl-issue-dest-fat32 = This drive uses FAT32, which cannot hold files over 4 GB. Pick an NTFS or exFAT drive.
zl-issue-dest-system-folder = Pick a folder outside Windows.
zl-issue-dest-inside-zalo = Pick a folder outside Zalo's own folders.
zl-issue-not-found = { $name } was not found.
zl-issue-already-linked = { $name } is already on another drive.
zl-issue-contains-links = { $name } contains links to other places, so it is not moved.
zl-issue-dest-same-drive = { $name } is already on that drive. Pick another drive.
zl-issue-dest-not-empty = { $path } already exists and is not empty. Pick another folder or empty it.
zl-issue-not-enough-space = Not enough free space: { $need } needed, { $have } free.
zl-issue-zalo-running = Quit Zalo first ({ $names } is running).
zl-issue-not-linked = { $name } is not on another drive.
zl-issue-broken-link = The data of { $name } is missing. Plug in the drive that holds it first.
zl-issue-link-target-root = { $name } points to a whole drive, which cannot be moved back safely.
zl-issue-dest-removable = { $drive } is a removable drive.

zl-reason-cancelled = you cancelled. Nothing changed.
zl-reason-verify-failed = the copy did not match the original, so it was deleted and the original kept.
zl-reason-io-restored = a file could not be copied or moved. Everything was put back.
zl-reason-io-needs-attention = a file could not be moved and the folder could not be fully put back. Both copies are kept.
zl-reason-staging-exists = a folder left by an earlier move is in the way.
zl-reason-journal-pending = an earlier move of this folder is still unfinished.
zl-reason-dest-inside-source = the destination is inside the folder itself.
zl-reason-not-absolute = the path is not complete.

zl-junk-title = Clean Zalo
zl-junk-intro = Zalo rebuilds the Safe items by itself. Photos and videos you opened download again from the chat, but Zalo does not keep very old ones forever. Your messages and the files you saved stay. Items go to the quarantine first, so you can get them back from the cleanup history.
zl-junk-scanning = Looking for what can be cleaned…
zl-junk-none = Nothing to clean in Zalo right now.
zl-junk-running = Cleaning…
zl-junk-go = Clean { $size }
zl-junk-open-clean = Open Clean
zl-junk-confirm-title = Clean these Zalo items?
zl-kept = Kept:

zl-rule-cache = Cache
zl-rule-thumbnails = Previews of links and files
zl-rule-logs = Logs and crash reports
zl-rule-update-package = Installed update packages
zl-rule-old-versions = Older Zalo versions
zl-rule-viewed-media = Photos and videos you opened
zl-rule-mac-cache = Cache
