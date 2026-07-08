# Gothic 1 Remake: Save manipulation tool

CLI tool for decompression, modification, and recompression of Gothic 1 Remake save files. In pre-alpha state.

Done to make my life easier while the devs work through their bugs. AI is being used for brainstorming, not for implementation.

## But how does it work?

It doesn't. TBD.

The aim is to take a savefile, decompress it into an editable blob, edit, then recompress it back into a G1R-###.sav container.

**You will need your own copy of liboo2corelinux64.so.9** (linux only pre-alpha). Unless someone has an MIT Kraken decoder, using ooz or any other decryption software will require me to change the license from MIT to GPL.

In your CLI:

```text
export OODLE_LIB=/path/to/liboo2corelinux64.so.9
cargo build --release
cargo test -p gothic-save
```

If you've linked the .so, you should see a proper build.

## File Structure

```text
gothic-remake-rust-save-manipulation-tool/
├── Cargo.toml              # workspace: gothic-save + gothic-save-cli
├── rust-toolchain.toml     # Rust 1.85.0
├── crates/
│   ├── gothic-save/        # library
│   │   └── src/
│   │       ├── lib.rs      # re-exports Save, Error
│   │       ├── save.rs     # raw byte read/write only
│   │       └── error.rs    # Io + InvalidFormat
│   └── gothic-save-cli/    # binary
│       └── src/main.rs     # `gothic-save info <path>`
└── README.md
```

### Oodle?

Gothic 1 Remake savefiles are roughly "containers" that have 4 components. Containers consist of headers, a chunk table, compressed blobs, and a trailer of bytes. The header holds metadata, the chunks are compressed via Oodle Kraken, and then followed by the trailer.

┌─────────────────────────────────────────────
│  HEADER (plaintext-ish metadata)
│    - "Oodle" marker
│    - total uncompressed size (appears twice)
│    - total compressed size
│    - chunk table: (comp_len, unc_len) pairs
├─────────────────────────────────────────────
│  COMPRESSED CHUNKS (Oodle Kraken)
│    chunk 0: up to 128 KiB uncompressed
│    chunk 1: ...
│    chunk N: ...
├─────────────────────────────────────────────
│  TRAILER (bytes after compressed data)
└─────────────────────────────────────────────

### Remaining Work for Alpha

1. Validate + export lists
2. Apply pipeline + pack
3. Security pentest and considerations
4. Documentation

### Proposed E2E Alpha flow

#### Overall flow

```mermaid
graph LR
  sav["game.sav"] --> expCmd["export"]
  expCmd --> yaml["game.sav.edit.yaml"]
  yaml --> userEdit["User edits file"]
  userEdit --> packCmd["pack"]
  sav --> packCmd
  packCmd --> out["game.fixed.sav"]

  subgraph core ["gothic-save"]
    expCmd
    packCmd
  end
```

#### Export pipeline

```mermaid

flowchart TB
  sav["game.sav"]
  yaml["game.sav.edit.yaml"]

  subgraph export_flow ["export"]
    E1["Read .sav"]
    E2["Container parse + Oodle decompress"]
    E3["List attributes, inventory, quests, passages"]
    E4["Build Sidecar, write YAML"]
    E1 --> E2 --> E3 --> E4
  end

  sav --> export_flow
  export_flow --> yaml

```

#### Pack Pipeline

```mermaid
flowchart TB
  sav["game.sav"]
  yaml["game.sav.edit.yaml"]
  out["game.fixed.sav"]

  subgraph pack_flow ["pack"]
    P1["Read original .sav and YAML"]
    P2["Decompress payload"]
    P3["Diff sidecar vs live lists"]
    P4["Apply edits in fixed order"]
    P5["Validate payload"]
    P6["Rebuild container and Oodle compress"]
    P7["Atomic write temp then rename"]
    P1 --> P2 --> P3 --> P4 --> P5 --> P6 --> P7
  end

  sav --> pack_flow
  yaml --> pack_flow
  pack_flow --> out
```

---

## Security and risks

Your save data may become malformed. **Always make a backup save.**

This is a **local CLI** — it reads and writes files you point it at. There is no network surface in v0. Risk increases when processing untrusted saves or YAML from others, or when the Oodle library path is attacker-controlled.

### Threat model

| Scenario | Risk |
|----------|------|
| Editing your own saves with Oodle copied from your game install | Low |
| Opening saves or sidecar YAML from untrusted sources (Discord, mods) | Medium |
| Running with a malicious `OODLE_LIB` or cwd `.so` | High — arbitrary native code execution |

### Known risks

- **Oodle native library** — The tool loads `liboo2corelinux64.so.9` via `libloading`. Only use a copy from your Gothic 1 Remake install. Set `OODLE_LIB` explicitly if unsure. Never use a `.so` from an untrusted source.
- **Decompression bombs** — A small `.sav` can expand to a very large payload. Planned mitigations: size caps before decompress and allocate.
- **Malformed saves** — Crafted binary data can cause excessive memory use or parser failures. Planned mitigations: bounds-checked parsing, no panics on untrusted input, `validate()` before write.
- **YAML sidecar abuse** — Alias expansion or huge maps can exhaust memory. Planned mitigations: file size caps, safe YAML loading, strict `format` checking.
- **Unintended overwrite** — `pack -o` can clobber files. Always back up saves. Planned mitigation: require `--force` to overwrite.
- **Stale sidecar** — If the game updates the save between `export` and `pack`, edits may not match your intent. Always pass the same original `.sav` to `pack`.

### Planned mitigations

Full implementation requirement summary:

- Size limits on read, decompress, and YAML parse
- `validate()` after edits; fail closed with no partial output
- Atomic write (temp file + rename); `--force` for overwrite
- Canonical Oodle path reported by `gothic-save doctor`
- Optional source hash in sidecar to detect save/sidecar mismatch
- `cargo audit` in CI once dependencies are added

### Oodle setup (when implemented)

Copy `liboo2corelinux64.so.9` from your game install, then either:

```bash
export OODLE_LIB=/path/to/liboo2corelinux64.so.9
```

or place it at `~/.config/gothic-save/liboo2corelinux64.so.9`.

**Linux builds target x86_64.** ARM hosts need an amd64 binary and `.so`, or an equivalent setup.

---

## Misc

- If you're on a debian-based linux kernal, this helps find where your saves are.

```bash
rg --files "$HOME/.steam/debian-installation/steamapps/compatdata" | rg '/Saved/SaveGames/G1R-[0-9]{3}\.sav$'
```

- Windows saves are a lot easier to find with cmd

```bash
dir "%LOCALAPPDATA%\G1R\Saved\SaveGames\G1R-*.sav"
```

- [Idea "stolen" from Xetoxyc's web application](https://github.com/Xetoxyc/gothic-remake-savegame-editor/tree/main)
