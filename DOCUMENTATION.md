# Technical Documentation

## File Structure

```text
gothic-remake-rust-save-manipulation-tool/
├── Cargo.toml              # workspace: gothic-save + gothic-save-cli
├── rust-toolchain.toml     # Rust 1.85.0
├── crates/
│   ├── gothic-save/        # library
│   │   └── src/
│   │       ├── container.rs # Savefile parsing
│   │       ├── error.rs    # Io + Invalid Format
│   │       ├── lib.rs      # re-exports Save, Error, Oodle
│   │       ├── limits.rs   # constraints
│   │       ├── oodle.rs    # oodle compress/decompress
│   │       └── save.rs     # raw byte read/write only
│   └── gothic-save-cli/    # binary
│       └── src/main.rs     # `gothic-save info <path>`
└── README.md
```

## Oodle?

Gothic 1 Remake savefiles are roughly "containers" that have 4 components. Containers consist of headers, a chunk table, compressed blobs, and a trailer of bytes. The header holds metadata, the chunks are compressed via Oodle Kraken, and then followed by the trailer.

## Proposed E2E Alpha flow

### Overall flow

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

### Export pipeline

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

### Pack Pipeline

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

___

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
