// Typed bridge to the Zalo view (src-tauri/src/commands/zalo.rs).

import { call } from "../api";
import type { Drive, FolderKind, MovePlan, MoveResult, ZaloStatus } from "./types";

export const zaloApi = {
  /** Folders, sizes and placement; finishes or undoes a move cut short first. */
  status: () => call<ZaloStatus>("zalo_status"),
  /** Fixed and removable drives, with free space. */
  drives: () => call<Drive[]>("zalo_drives"),
  /** Check a move without doing it. */
  plan: (kinds: FolderKind[], dest: string | null, back: boolean) => call<MovePlan>("zalo_plan", { kinds, dest, back }),
  /** Check again and move. Progress: `zalo-progress` events. */
  move: (kinds: FolderKind[], dest: string | null, back: boolean, acceptRemovable: boolean) =>
    call<MoveResult>("zalo_move", { kinds, dest, back, acceptRemovable }),
  cancel: () => call<void>("zalo_cancel"),
  reveal: (path: string) => call<void>("zalo_reveal", { path }),
};
