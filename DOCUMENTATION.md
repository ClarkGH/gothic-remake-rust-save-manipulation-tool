# Technical Documentation

The goal: open a Gothic 1 Remake save, turn the parts you can change into a plain text file, and build a new save from your edits. The tool writes a new save file instead of changing yours in place. This page explains how it works and what's built so far.

## File Structure

```text
gothic-remake-rust-save-manipulation-tool/
├── Cargo.toml              # workspace: gothic-save + gothic-save-cli
├── rust-toolchain.toml     # Rust 1.85.0
├── crates/
│   ├── gothic-save/        # library
│   │   ├── src/
│   │   │   ├── attributes.rs # hero stats (Strength, SkillPoints, ...)
│   │   │   ├── container.rs # Savefile parsing, decompress, rebuild
│   │   │   ├── edit.rs     # export + pack pipeline, re-export check
│   │   │   ├── error.rs    # error types, tagged with the failing stage
│   │   │   ├── gvas.rs     # save structure reader + validate
│   │   │   ├── inventory.rs # hero item counts
│   │   │   ├── io.rs       # size-capped reads, temp-file-then-rename writes
│   │   │   ├── lib.rs      # public API
│   │   │   ├── limits.rs   # constraints
│   │   │   ├── oodle.rs    # oodle compress/decompress
│   │   │   ├── ops.rs      # length-changing edits (quest states)
│   │   │   ├── passages.rs # story flags
│   │   │   ├── quests.rs   # quest states
│   │   │   ├── sidecar.rs  # the TOML edit file
│   │   │   └── text.rs     # escapes control characters before printing
│   │   └── tests/
│   │       └── roundtrip.rs # needs Oodle; real saves go in tests/fixtures/ (gitignored)
│   └── gothic-save-cli/    # binary
│       └── src/main.rs     # info, export, pack, doctor
└── README.md
```

## Oodle?

Gothic 1 Remake savefiles are roughly "containers" that have 4 components. Containers consist of headers, a chunk table, compressed blobs, and a trailer of bytes. The header holds metadata, the chunks are compressed via Oodle Kraken, and then followed by the trailer.

## Proposed E2E Alpha flow

The edit file is TOML rather than YAML: TOML has no aliases, so a hostile edit file can't use them to blow up memory.

### Overall flow

```mermaid
graph LR
  sav["game.sav"] --> expCmd["export"]
  expCmd --> toml["game.sav.edit.toml"]
  toml --> userEdit["User edits file"]
  userEdit --> packCmd["pack"]
  sav --> packCmd
  packCmd --> out["game.fixed.sav"]

  subgraph core ["gothic-save"]
    expCmd
    packCmd
  end
```

### Export pipeline

```mermaid

flowchart TB
  sav["game.sav"]
  toml["game.sav.edit.toml"]

  subgraph export_flow ["export"]
    E1["Read .sav, record its SHA-256"]
    E2["Container parse + Oodle decompress"]
    E3["List attributes, inventory, quests, passages"]
    E4["Build Sidecar, write TOML"]
    E1 --> E2 --> E3 --> E4
  end

  sav --> export_flow
  export_flow --> toml

```

### Pack Pipeline

```mermaid
flowchart TB
  sav["game.sav"]
  toml["game.sav.edit.toml"]
  out["game.fixed.sav"]

  subgraph pack_flow ["pack"]
    P1["Read original .sav and TOML"]
    P2["Check SHA-256 matches, decompress payload"]
    P3["Diff sidecar vs live lists"]
    P4["Apply edits in fixed order"]
    P5["Re-read edited payload: only intended values changed"]
    P6["Validate payload"]
    P7["Rebuild container and Oodle compress"]
    P8["Atomic write temp then rename"]
    P1 --> P2 --> P3 --> P4 --> P5 --> P6 --> P7 --> P8
  end

  sav --> pack_flow
  toml --> pack_flow
  pack_flow --> out
```

### Edit file keys

Items, quests and attributes are named by their in-game ids, e.g. `ItMi_Gold`. When the same id appears more than once (two stacks of gold), the extras are numbered: `"ItMi_Gold#2"`. Numbering follows the order in the save, so an edit file only works with the save it was exported from. `pack` checks this with the SHA-256 recorded at export.

## Manual testing

These steps check a real save end to end: first without the game, then in it. They work on copies, so your original save stays untouched until the last step.

**1. Build and check Oodle**

```bash
cargo build --release
alias gs=$PWD/target/release/gothic-save
gs doctor            # prints the library path, its SHA-256 and "Loads OK"
```

**2. Copy a save and export it**

```bash
mkdir -p ~/g1r-test && cp /path/to/G1R-007.sav ~/g1r-test/ && cd ~/g1r-test
cp G1R-007.sav G1R-007.backup.sav
gs info G1R-007.sav  # slot name, sizes, "Structure valid"
gs export G1R-007.sav
```

**3. Edit `G1R-007.sav.edit.toml`.** Change values you'll recognize in game (`SkillPoints`, `ItMi_Orenugget`, a quest state). Delete lines you don't care about.

**4. Pack, then check that only your edits changed**

```bash
gs pack G1R-007.sav G1R-007.sav.edit.toml -o G1R-007.fixed.sav   # lists each change
gs export G1R-007.fixed.sav -o fixed.toml
diff G1R-007.sav.edit.toml fixed.toml
```

The diff should show only `source`, `source_sha256` and the lines you edited.

**5. Check that bad input is refused.** Each of these should print an error and write nothing:

| Try | Expected error |
|---|---|
| Run the same `pack` again without `--force` | already exists |
| Add `ItMi_Fake = 1` under `[inventory]` | is not in this save |
| Set a quest to `"Done"` | lists the valid states |
| `gs pack G1R-007.fixed.sav G1R-007.sav.edit.toml -o x.sav` | exported from a different save |

**6. Load it in the game**

1. Close the game.
2. Turn off Steam Cloud for Gothic 1 Remake (Properties → General). Otherwise Steam may put the old save back.
3. Copy `G1R-007.fixed.sav` over the game's copy, keeping the name `G1R-007.sav`. On Steam/Proton the folder is `~/.steam/debian-installation/steamapps/compatdata/1297900/pfx/drive_c/users/steamuser/AppData/Local/G1R/Saved/SaveGames/`.
4. Launch, load the save and check your values.

If anything looks wrong, copy `G1R-007.backup.sav` back.

___

## Security

Your save data may become malformed. **Always make a backup save.**

This is a **local CLI**. It reads and writes only the files you point it at and makes no network connections.

### Oodle library

The tool loads `liboo2corelinux64.so.9`, Epic's proprietary compression library. It isn't included here; you supply your own copy. Loading a library runs its code, so:

- Only use a copy you trust.
- Keep it at `~/.config/gothic-save/liboo2corelinux64.so.9`, or point `OODLE_LIB` at it.
- Make it writable only by you: `chmod 600 ~/.config/gothic-save/liboo2corelinux64.so.9`.

### Saves and edit files from other people

Treat saves and edit files from Discord, mods or other players like any download: back up first, and prefer editing your own saves.

### What the tool protects

| Protection | What it means for you |
|---|---|
| Size limits on saves and decompressed data | A tiny crafted save can't expand to fill your memory |
| Bounds-checked chunk table | A save with bogus sizes is rejected with an error |
| Decompressed size must match the header | A truncated or tampered save is rejected |
| No downloads | The tool never fetches Oodle or anything else from the internet |
| Edit file checks | Oversized files, unknown keys, bad quest states, out-of-range numbers and non-finite stats are rejected |
| Same-save check | An edit file only applies to the save it was exported from, unless you pass `--ignore-source-hash` (numbered keys still refuse) |
| Read-back check | After editing, the tool re-reads the save; if anything but your edits changed, nothing is written |
| Safe output | Writes a temp file then renames it; won't overwrite without `--force`, and never writes through a symlink |
| Clean terminal output | Control characters from saves and edit files are escaped before printing |
