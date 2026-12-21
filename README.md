<p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="design/brand/tini-logo-white.svg">
    <img src="design/brand/tini-logo.svg" alt="Tini" height="44">
  </picture>
</p>

**Hear it. Keep it.** Tini is a tiny desktop companion for Spotify, for Windows and macOS. It's free and open source.

A song you like comes on in a mix. Press one shortcut and Tini saves it to a playlist, without leaving what you're doing.

## Features

- **One shortcut, anywhere.** `Ctrl+Alt+S` on Windows, `⌃⌥S` on Mac, saves the song that's playing, even from a game or a full-screen video. You can change it.
- **Your choice of playlist.** A private **Tini Picks** playlist that Tini creates for you, with Tini's cover, **Liked Songs**, or one of your own playlists. A song that's already there isn't added twice.
- **Works with any Spotify device.** Tini follows your Spotify account, so it also sees what's playing on your phone, a speaker or the TV.
- **Now playing card.** When a new song starts by itself, a small card with the cover, title and artist appears in the corner of your choice for a few seconds, with its own **Save** button. When you change the song yourself, it stays hidden.
- **Saved confirmation.** A small pill at the bottom of the screen says where the song went, or why it couldn't be saved.
- **History.** The songs you saved with Tini, newest first. Click one to open it in Spotify.
- **Mini player.** A slim always-on-top bar with previous, play/pause, next and save.
- **Lives in the tray** (the menu bar on Mac). Closing the window doesn't quit Tini, and it can start when you log in.
- **Updates itself.** Tini looks for a new version once a day and downloads it in the background. Restart from the **About** tab to install it.

## Download

Get the latest version from the [Releases](../../releases) page: the `.exe` installer for Windows, the `.dmg` for Mac (Apple Silicon and Intel).

The Mac app is signed and notarized by Apple, so it opens like any other app.

The Windows installer isn't code-signed yet, so SmartScreen shows a warning the first time. Choose **More info**, then **Run anyway**.

## Connecting Spotify

Spotify only lets an app in Development Mode be used by a handful of accounts that its owner adds by hand. So each person connects Tini through a free Spotify app of their own, once. Tini walks you through it in its **How to** tab:

1. **Create an app** on the [Spotify Developer Dashboard](https://developer.spotify.com/dashboard), signed in with a **Spotify Premium** account. Name and description can be anything; tick **Web API**.
2. **Add the Redirect URI** `http://127.0.0.1:43821/callback` to the app.
3. **Add yourself under User Management** in the app's Settings: your name and the e-mail of your Spotify account. Spotify asks for this even for the app's owner.
4. **Paste the app's Client ID** into Tini and press **Connect**.

Tini signs in with OAuth (PKCE), so it never needs the app's client secret. Your sign-in stays on your computer. See [Privacy](PRIVACY.md).

## Development

You need [Node.js](https://nodejs.org) 22+, [Rust](https://rustup.rs), and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS.

```bash
npm install
npm run tauri dev
```

To build an installer for the machine you're on:

```bash
npm run tauri build
```

Every push runs the checks and tests on GitHub Actions. Pushing a version tag such as `v0.3.5` builds the Windows and macOS installers and publishes them as a release. To release a new version, bump `version` in `package.json`, `src-tauri/tauri.conf.json` and `src-tauri/Cargo.toml`, then tag and push.

Updates are signed. The release build needs the signing key in the repository secret `TAURI_SIGNING_PRIVATE_KEY`; the matching public key is in `src-tauri/tauri.conf.json`. To build an installer yourself without the key, set `"createUpdaterArtifacts": false` in that file.

The Mac app is signed with a Developer ID certificate and notarized. The release build reads the certificate from the secrets `APPLE_CERTIFICATE` (the `.p12`, base64), `APPLE_CERTIFICATE_PASSWORD` and `APPLE_SIGNING_IDENTITY`, and the App Store Connect API key from `APPLE_API_ISSUER`, `APPLE_API_KEY` (the key ID) and `APPLE_API_PRIVATE_KEY` (the `.p8` file's contents). Without them, a Mac build is signed ad hoc.

The Windows build also makes the Microsoft Store package (`src-tauri/msix/make-msix.ps1`), kept as a build artifact for upload to Partner Center. It's the same `tini.exe`: from a package, Tini leaves updates to the Store and starts at login through the package's startup task.

The Mac App Store edition is built with the `app-store` feature and `src-tauri/tauri.appstore.conf.json`, which turn on the App Sandbox (`src-tauri/appstore/Entitlements.plist`), turn off the updater, and make Tini a login item instead of a launch agent:

```
npm run tauri build -- --features app-store --target universal-apple-darwin --config src-tauri/tauri.appstore.conf.json
```

It needs the Mac App Store provisioning profile at `src-tauri/appstore/embedded.provisionprofile` and an Apple Distribution certificate. On a version tag (or a manual run with **app_store** ticked), the `app-store` job builds it, packages it as a signed `.pkg` and uploads it to App Store Connect. It reads the secrets `MAS_APP_CERTIFICATE` and `MAS_INSTALLER_CERTIFICATE` (the Mac App Distribution and Mac Installer Distribution `.p12` files, base64), `MAS_CERTIFICATE_PASSWORD`, `MAS_PROVISIONING_PROFILE` (base64) and the App Store Connect API key above.

### Project layout

```
index.html   main window           hud.html     save confirmation
mini.html    mini player           toast.html   now-playing card
src/                               window scripts and styles (TypeScript, no framework)
src-tauri/src/
  service.rs      MusicService trait: the interface every music service implements
  spotify.rs      Spotify sign-in and Web API
  state.rs        app state, following playback, saving the current song
  updates.rs      checking for, downloading and installing new versions
  store.rs        the store editions (Microsoft Store, Mac App Store)
  media_watch.rs  instant song-change signals from the system
  windows.rs      window creation and placement
  history.rs      the songs saved with Tini
  config.rs       settings (saved as JSON in the app's config folder)
  lib.rs          commands, tray menu, global shortcut, startup
```

### Adding another service

Implement `MusicService` (`src-tauri/src/service.rs`) in a new module, such as `apple_music.rs`, and return it from `AppState::service()`. The windows, shortcut and card only talk to that trait.

## Roadmap

- YouTube Music and Apple Music.
- More than one shortcut, each saving to a different playlist.
- Keep the sign-in in the system keychain.
- Code signing on Windows.

## Support

Tini is free. If it saves you a song now and then, you can [support it on GitHub Sponsors](https://github.com/sponsors/hasanyalcinkaya).

## License

[MIT](LICENSE)
