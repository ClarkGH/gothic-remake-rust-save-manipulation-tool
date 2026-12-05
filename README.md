# Gothic 1 Remake: Save manipulation tool

CLI tool for decompression, modification, and recompression of Gothic 1 Remake save files on Linux machines. Left in an alpha state.

Done to make my life easier while the devs worked through their bugs. AI was used for brainstorming and wrote all of the modification implementation after decompression/recompression were written by me.

Throw-away side-project. This was for me to learn Rust with on a topic I was interested in. If you find use in it, that's amazing!

## But how does it work?

Tested off of a chapter 2 save months after finishing the game.

The aim was to take a savefile, decompress it into an editable blob, edit, then recompress it back into a G1R-###.sav container. I succeeded. Big gains.

The editable blob will be a TOML file: `gothic-save export` writes it next to your save, you edit it, and `gothic-save pack` builds a new save from the original plus your edits.

**You will need your own copy of liboo2corelinux64.so.9** (linux only pre-alpha). Unless someone has an MIT Kraken decoder, using ooz or any other decompression software will require me to change the license from MIT to GPL.

In your CLI:

```text
export OODLE_LIB=/path/to/liboo2corelinux64.so.9
cargo build --release
cargo test -p gothic-save
```

Or skip `OODLE_LIB` and keep the library at `~/.config/gothic-save/liboo2corelinux64.so.9`.

The build doesn't need the .so; the tool loads it when it runs. Tests that open a real save will need it.

## Usage

Back up your save first. The tool writes a new file and never changes your original.

```text
gothic-save doctor                        # finds and loads the Oodle library
gothic-save export G1R-007.sav            # writes G1R-007.sav.edit.toml
# edit the TOML; delete any lines you don't want to touch
gothic-save pack G1R-007.sav G1R-007.sav.edit.toml -o G1R-007.fixed.sav
```

Copy the `.fixed.sav` over your save (keep the backup) and load it in the game.

| Section | Values |
|---|---|
| `[attributes]` | Hero stats, e.g. `SkillPoints = 100.0` |
| `[inventory]` | Item counts, e.g. `ItMi_Orenugget = 5000` (0 to 2,000,000,000) |
| `[quests]` | `None`, `Available`, `Running`, `Succeeded` or `Failed` |
| `[passages]` | Story flags, e.g. `Balor_PlayerCheating = 0` |

Keys ending in `#2`, `#3` are repeats (a second stack of arrows), so an edit file only works with the save it came from. `pack` refuses anything else.

## Remaining Work

1. Load an edited save in the game and confirm the changes stick
2. Fuzz the save parser (needs nightly Rust and `cargo-fuzz`)
3. Decide on a known-hash check for the Oodle library

## Security and risks

Your save data may become malformed. **Always make a backup save.**

This is a **local CLI** — it reads and writes files you point it at. There is no network surface in v0. Risk increases when processing untrusted saves or edit files from others.

For maximum safety edit your own save files and secure your own oodle library. See [Security](DOCUMENTATION.md#security) for how.

## Misc

- If you're on a Debian-based Linux distro, this may help find save locations.

```bash
rg --files "$HOME/.steam/debian-installation/steamapps/compatdata" | rg '/Saved/SaveGames/G1R-[0-9]{3}\.sav$'
```

- Windows saves are a lot easier to find with cmd. The tool itself is Linux-only for now, so copy the save to a Linux machine to edit it. Otherwise there are plenty of windows tools available.

```bat
dir "%LOCALAPPDATA%\G1R\Saved\SaveGames\G1R-*.sav"
```
## Compared with Xetoxyc's Python editor

- [Idea from Xetoxyc's web application](https://github.com/Xetoxyc/gothic-remake-savegame-editor/tree/main)

Ported from version 1.1.0. On a real save, the export and edits matched it exactly. Upstream 1.7.0 differs in a few places:

| Area | Python 1.7.0 | This tool |
|---|---|---|
| Finding the hero's inventory | Fixed the same way as here | Same |
| Repeated items (two arrow stacks) | Merged into one entry; an edit changes every stack | Kept apart as `ItAm_Arrow` and `ItAm_Arrow#2` |
| Very long quest names (about 120+ characters) | Shown as `(unknown)` | Read in full |

Details in [Testing and confidence](DOCUMENTATION.md#testing-and-confidence).

