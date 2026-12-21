# Changelog

What changed in each version of Tini, newest first.

## 0.3.5

- macOS: Tini is signed and notarized by Apple. It opens without the "Apple could not verify" warning, wherever you downloaded it from.

## 0.3.4

- Saving to **Tini Picks** checks that the playlist is still there. If you deleted it, Tini makes a new one; if you renamed it, Tini keeps using it.
- **Tini Picks** is always made private, so it isn't on your profile. The **Show on my profile** switch is gone.
- Saving to a playlist you picked only adds the song. Tini never changes that playlist's settings.
- The window has one solid dark colour on Windows and macOS, with no see-through glass, so it looks the same everywhere and stays readable on any desktop.
- macOS: the logo sits under the window buttons.
- Shortcut: made of Ctrl, Alt or both with a letter or number; on a Mac ⌃, ⌥ and ⌘. Shift and the Windows key are no longer used.
- Shortcut: **Reset** stays off when the shortcut already is the default, even if you typed it in yourself.

## 0.3.3

- **About** has **Support** and **Updates** side by side, each with its own button.
- The release page starts with the two downloads you need: the Windows installer and the Mac app. The Windows `.msi` is gone; use the `.exe` installer.

## 0.3.2

- Tini updates itself. It looks for a new version when it starts and once a day, downloads it in the background, and installs it when you choose **Restart to update** in the **About** tab. You can also press **Check for updates** there.
- Updates are signed, and Tini installs only an update with a valid signature.
- From 0.3.1 or older, install this version by hand once. Later versions arrive by themselves.

## 0.3.1

- Choose the screen corner the now-playing card appears in, under **Card → Position**.
- **Tini Picks** can be shown on your Spotify profile or kept private, with a switch in **General**.
- **Tini Picks** gets Tini's cover. You can still change it in Spotify; Tini sets it only once. If you connected before this version, connect Spotify once more for the cover to appear.
- The mini player can be dragged from anywhere except its buttons.
- The plus button in the mini player is a little bigger and sits centred.
- The mini player's close button now sits on its top-left corner, so it no longer covers the album art.
- macOS: the window uses the Mac's own close and minimise buttons, top left.
- macOS: Tini opens its window when you start it and when you click it in the Dock.
- macOS: the mini player always comes back on a screen, at its normal size.
- macOS: the app is signed ad hoc, so it opens with **Open Anyway** instead of being reported as damaged.

## 0.3.0

The first public version, for Windows and macOS.

- Save the song that's playing with one shortcut, from any app: `Ctrl+Alt+S` on Windows, `⌃⌥S` on Mac.
- Save to Tini's own **Tini Picks** playlist, **Liked Songs** or one of your playlists, without duplicates.
- Now-playing card when a new song starts by itself, a confirmation after each save, a mini player and a history of saved songs.
- Connect Spotify through your own free Spotify app, with step-by-step help in the **How to** tab.
- Reacts to song changes right away: through the system media controls on Windows, and through the Spotify app's own signal on macOS.
