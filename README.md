# Gothic 1 Remake: Save manipulation tool

CLI tool for decompression, modification, and recompression of Gothic 1 Remake save files on Linux machines. In pre-alpha state.

Done to make my life easier while the devs work through their bugs. AI is being used for brainstorming and some of the implementation.

## But how does it work?

It doesn't. TBD.

The aim is to take a savefile, decompress it into an editable blob, edit, then recompress it back into a G1R-###.sav container.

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

## Remaining Work for Alpha

1. Test recompress against real saves (decompress and recompress are done)
2. Validate + export lists to TOML
3. Pack for attributes, inventory, and story flags
4. Pack for quest states
5. Security pentest and considerations
6. Documentation (WIP)

---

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

- [Idea "stolen" from Xetoxyc's web application](https://github.com/Xetoxyc/gothic-remake-savegame-editor/tree/main)
