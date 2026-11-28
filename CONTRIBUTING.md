# Contributing to Ecco DL

Thanks for wanting to help! Bug reports, ideas and code are all welcome.

## Reporting a bug or suggesting a feature

Use the [issue forms](../../issues/new/choose). For a bug, please include your Ecco DL version, your Windows version, the steps to reproduce it and, if possible, the playlist link (if it's public).

## Working on the code

### Requirements

1. [Rust](https://rustup.rs) (MSVC toolchain) and the Build Tools for Visual Studio with "Desktop development with C++".
2. [Node.js](https://nodejs.org) 20 or newer.
3. WebView2, which ships with Windows 10 and 11.
4. In `src-tauri/bin/` (not tracked by git): `ffmpeg.exe` (any Windows build) and `deno.exe` (from the npm package `@deno/win32-x64`). yt-dlp is downloaded by the app itself.

### Running Ecco DL

```powershell
npm install
npm run tauri dev      # dev mode with hot reload
npm run tauri build    # builds the app in src-tauri\target\release\
```

You can also build it from Linux: `npx tauri build --target x86_64-pc-windows-gnu` (needs `mingw-w64`).

### Checks

```bash
npm run check                 # TypeScript and Svelte
cd src-tauri && cargo test    # Rust
```

### Project layout

```
src/                  Interface (Svelte)
  lib/components/     Tag fixer, language picker, window buttons
  lib/i18n/           Translations (one file per language in locales/)
src-tauri/src/        Native side (Rust): download engine, tags,
                      MusicBrainz tag fixer
```

### Translations

Every text shown in the app lives in `src/lib/i18n/locales/<code>.ts`, keyed like `"tags.title"`. French (`fr.ts`) is the reference: a key missing in another language falls back to it. Counts use `.one`, `.few`, `.other`… forms picked by the language's plural rules. Messages coming from the Rust side are sent as `@key` (or `@key|detail`) and translated from the `be.*` keys.

### Guidelines

- Never change a user's file without a backup they can restore.
- Don't add any account, API key or token: everything must work with public services.
- Write commit messages in English, in the imperative ("Add…", "Fix…").
- One topic per pull request, with a screenshot for visual changes.

By contributing, you agree that your work is released under the [MIT license](LICENSE) of the project.
