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

## Remaining Work for Alpha

1. Validate + export lists
2. Apply pipeline + pack
3. Security pentest and considerations
4. Documentation (WIP)

---

## Security and risks

Your save data may become malformed. **Always make a backup save.**

This is a **local CLI** — it reads and writes files you point it at. There is no network surface in v0. Risk increases when processing untrusted saves or YAML from others, or when the Oodle library path is attacker-controlled.

For maximum safety edit your own save files and secure your own oodle library.

## Misc

- If you're on a debian-based linux kernal, this may help find save locations.

```bash
rg --files "$HOME/.steam/debian-installation/steamapps/compatdata" | rg '/Saved/SaveGames/G1R-[0-9]{3}\.sav$'
```

- Windows saves are a lot easier to find with cmd

```bash
dir "%LOCALAPPDATA%\G1R\Saved\SaveGames\G1R-*.sav"
```

- [Idea "stolen" from Xetoxyc's web application](https://github.com/Xetoxyc/gothic-remake-savegame-editor/tree/main)
