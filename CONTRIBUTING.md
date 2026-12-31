# Contributing to Lunet

Read the [design notes](docs/DESIGN.md) and [build instructions](BUILD-LUNET.md) before working on a change. Open an issue for a reproducible problem. Keep diagnostic reports and screenshots free of personal data.

## Building

[Rust](https://rustup.rs) and the Visual Studio C++ build tools are all that is needed.

```
cargo build -p lunet-shell --profile fast     builds in seconds, runs like the release
target\fast\lunet.exe --try                   beside your taskbar, no keys taken
```

Please use `--try` while working. If you do hide the taskbar and something goes wrong, `lunet --restore` brings it back.

## Before you send a change

```
cargo fmt --all
cargo clippy --workspace --all-targets
cargo test --workspace
```

- Logic belongs in `core`, with a test. A bug that can be tested gets a test that failed before the fix.
- A change to a view comes with a picture: `lunet --render home out.png`, dark and light, and once with `de` or `uk`, whose texts are
  longer. It also says which texts did not fit.
- Nothing may run while nothing happens. After a change to timers or animations, look at the processor time of an idle copy.
- Anything near the taskbar must survive `taskkill /F` at any moment.
- `unsafe` stays in `platform`, `compose` and the few window files of `shell`, close to the call that needs it.
- Texts of the interface go through `tr("…")`. English is the key; the other languages are files in `crates/core/src/lang/`, one line each.
  A sentence with a value in it is one text with `{}`, never pieces put together, because the order of words differs.
- New dependencies need a reason. There are few on purpose.

## Languages

A better translation is a change to one line in one file, and very welcome. Another language is a copy of `lang/pl.txt` and its name in
`languages!` in `i18n.rs`; the list in the settings, the detection of the language of Windows and `--render` pick it up, and a test checks that the file has
everything the others have. At the top of a file:

- `@tags`: what Windows calls the language, such as `zh-TW|zh-HK`. Only needed when it is not the name of the file.
- `@plural`: how many forms a number has: `one`, `one-other`, `french`, `czech`, `polish` or `east-slavic`. The texts with `one|many` as the key need as many forms.
  The number goes in front, or where a form has `{}`.
- `@long_date`, `@month_year`, `@months` (as in a date), `@months_nominative` (on their own), `@days`, `@days_short`, `@units`.
- `@add_…`: words that are understood when somebody adds an appointment or starts a timer, with commas between them. `@add_short` are those names of days
  that are also ordinary words, `@add_joiners` the words in front of a day or a time ("on", "at"), `@add_at` those of them that only stand before a time.

Look at the result with `lunet --render settings-general out.png de`, and at narrow places such as `quick`, `home`, `settings-bar` and `settings-ai`.
The command names the texts that were cut.

## Release checks

Run the workspace tests and check both release variants. Keep the desktop and portable manifests separate. A published version has immutable versioned asset URLs. Never commit a private signing key or local profile.

## Licensing

The motion, shapes and compose crates use MIT or Apache-2.0 at the user's choice. The project as a whole uses GPL-3.0-only. Retain existing notices for bundled tools.
