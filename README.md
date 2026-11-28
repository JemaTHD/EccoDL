<p align="center">
  <img src="docs/assets/logo.png" width="112" alt="Ecco DL logo">
</p>

<h1 align="center">Ecco DL</h1>

<p align="center">
  <b>Turn a YouTube playlist into a clean, tagged music folder.</b><br>
  The companion app of <a href="https://github.com/JemaTHD/Ecco">Ecco</a>, the music player for Windows.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D4?logo=windows&logoColor=white" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/version-1.2.0-7c5cff" alt="Version 1.2.0">
  <img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license">
  <img src="https://img.shields.io/badge/built%20with-Tauri%20%C2%B7%20Svelte%20%C2%B7%20Rust-orange" alt="Built with Tauri, Svelte and Rust">
</p>

<p align="center">
  <a href="#download">Download</a> ·
  <a href="#features">Features</a> ·
  <a href="#built-with">Built with</a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

<p align="center">
  <img src="docs/assets/screenshot.png" alt="Ecco DL" width="760">
</p>

## About Ecco DL

Paste a YouTube playlist link, pick a folder, click **Download**. Ecco DL saves every song as an MP3 or M4A file with the right title, artist, album, track number, year and cover, so your music looks great in [Ecco](https://github.com/JemaTHD/Ecco) or any other player.

It also comes with a tag fixer that cleans up the music you already have, using the MusicBrainz database.

## Download

1. Download the latest `EccoDL-<version>-portable-x64.zip` from the [Releases](../../releases/latest) page and extract it anywhere. Nothing to install.
2. Run `Ecco DL.exe`, keeping the other files next to it. The first launch takes a few seconds while Ecco DL prepares its download engine, and only happens once.
3. Windows may show "Windows protected your PC" because the app isn't signed yet: click **More info**, then **Run anyway**.

Requires Windows 10 or 11 (64-bit) and an internet connection.

## Features

**A playlist in a few clicks.**
Paste a link to a playlist or a single video. Ecco DL shows every track with its length, so you can untick the ones you don't want. Private or deleted videos are skipped automatically.

**MP3 or M4A.**
MP3 at 320 kb/s for compatibility with everything, or M4A to keep the original quality.

**Proper tags and covers.**
Titles like "Artist - Song (Official Video)" become a clean title and artist. Each file gets its album, album artist, track number, year and a square cover. When YouTube Music knows the real album, Ecco DL uses it.

**One playlist, one album.**
Prefer to see the playlist as a single album in your player? One checkbox, and every track uses the playlist's name as its album.

**Tidy folders.**
Ecco DL can create a folder named after the playlist. Run the same playlist again later and only the new songs are downloaded.

**Always up to date.**
The download engine updates itself in the background, so it keeps working when YouTube changes things.

**Fix the tags of your existing music.**
The **Fix tags** tab (*Corriger les tags*) scans a music folder and looks every album up on MusicBrainz, the database used by Lidarr and many music apps. You see what it found, sorted into *sure*, *to review* and *not found*, and you choose what to apply. Official covers are added from the Cover Art Archive. A backup is made before any change, and **Undo everything** puts your files back exactly as they were. No account or key needed.

**In your language.**
The whole app is available in 10 languages: English, Mandarin Chinese, Hindi, Spanish, Arabic, French, Bengali, Portuguese, Russian and Urdu. Pick one with the language button at the top right. Arabic and Urdu are shown right to left. Ecco DL starts in your Windows language when it's one of these, and in English otherwise.

**Same look as Ecco.**
The same translucent glass design, so both apps feel like one.

## Please download responsibly

Only download content you have the right to download, and respect the [YouTube Terms of Service](https://www.youtube.com/t/terms) and the copyright laws of your country. Ecco DL is meant for your own videos, content under a free license, and music you're allowed to keep offline.

## Built with

| | |
| --- | --- |
| **Languages** | Rust, TypeScript, Svelte, CSS |
| **App framework** | [Tauri 2](https://tauri.app) (native Windows app using WebView2) |
| **Interface** | [Svelte 5](https://svelte.dev), [Vite](https://vite.dev), [Lucide](https://lucide.dev) icons |
| **Download engine** | [yt-dlp](https://github.com/yt-dlp/yt-dlp), [FFmpeg](https://ffmpeg.org), [Deno](https://deno.com) |
| **Tags and covers** | [lofty](https://github.com/Serial-ATA/lofty-rs), [image](https://github.com/image-rs/image) |
| **Tag fixer** | [MusicBrainz](https://musicbrainz.org), [Cover Art Archive](https://coverartarchive.org) |

The interface is in French for now.

Want to build Ecco DL yourself? See [CONTRIBUTING.md](CONTRIBUTING.md).

## Contributing

Bug reports and ideas are welcome. Please read the [contributing guide](CONTRIBUTING.md) and follow the [code of conduct](CODE_OF_CONDUCT.md).

## Security

Please report security problems privately, as explained in [SECURITY.md](SECURITY.md).

## How this project was made

I'm gatien, and Ecco DL is my personal project, made to fill my [Ecco](https://github.com/JemaTHD/Ecco) library. I designed it, chose every feature and tested it on my own music, and I used AI ([Claude](https://claude.ai), by Anthropic) as a coding assistant to help me write the code and this documentation.

## License

Ecco DL is open source under the [MIT license](LICENSE).

yt-dlp, FFmpeg and Deno are separate projects with their own licenses. Music, videos and covers belong to their respective owners.
