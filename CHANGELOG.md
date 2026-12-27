# Changelog

All notable changes to Brian. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

Versions 0.2.1 and 0.2.2 were not published as downloads. Their changes come with 0.2.3.

## [0.2.5] - 2026-12-27

### Added

- "Only listen to my voice" (Settings, Voice). Brian learns your voice from 5 short sentences, and hands-free listening then ignores other people and the TV. Off by default. It needs a 27 MB download, which you start yourself, and runs on your computer. So far it has been tested with computer-made voices only. It is not a security lock.

## [0.2.4] - 2026-12-25

### Added

- A short guide for new users, shown once after the setup. The "Guide" link on the Setup page opens it again.
- Brian is now open source under the MIT licence. The download includes the licence and the notices for the libraries and fonts inside.
- Brian can draw what it sees: it remembers a picture that is on the screen and paints it in Paint, stroke by stroke, in colour. Tested live with one painting, on one PC, at 100% scaling.

### Changed

- When your command names a screen, Brian may cover the window there to do the job.
- Helper programs are looked for in the `tools` folder beside `brian.exe`, unless the settings name another place. No folder of the author's PC is built in any more. If you kept helpers elsewhere without naming the folder, set `tools_dir` in `settings.toml`.

### Fixed

- Typing in Notepad no longer loses or repeats letters.
- Notepad's text area is recognised as a place to type.

## [0.2.3] - 2026-12-24

### Added

- While hands-free listening is on, the star bubble turns into a liquid shape that ripples when you speak.
- Names that speech recognition gets wrong are matched by how they sound. If two fit, Brian asks.
- "Always do": tell Brian what to do every time, such as which Chrome profile to use. See and delete these on the Rules page.
- Answers such as "the small one" or "the other one" pick between two similar choices.

### Changed

- When Brian guesses a name before sending, paying, deleting or closing, the card shows the real name, when it can read it.

### Notes

- Only the Chrome profile and the screen choice are certain. Other "always" lines are followed as well as the model can.

## [0.2.2] - 2026-12-24

### Added

- A new look: sidebar, Home page, Activity page, Setup page and a guided first start. Light and dark.
- Several Gemini keys, with a backup key if Google refuses one.
- Export of the activity list as PDF, Text, Word or Markdown.
- Separate pages for Memory, Rules, Connectors, Skills, Voice and Bubble & cursor.
- More rule wordings, switching rules off, and trying a command against your rules.

### Changed

- Lower memory use. Helper programs that Brian started end with Brian.
- A job no longer shows, moves or resizes Brian's own window.
- Questions stay in the bubble's box with their choices.

### Fixed

- Closing a window or tab now needs your command or your yes.
- A click is moved only onto the control that its label really names.
- Brian stops and says so when steps keep doing nothing.

### Removed

- The Usage page, the Advanced section, the corner bar and phone remote control. Phone control is not part of the download.

## [0.2.1] - 2026-12-24

### Added

- Spoken replies with a local voice. Off by default. The voice files are not installed by the setup.

### Fixed

- The setup starts Ollama the way the app does.
- A slow answer from Google is no longer reported as a problem with your key.

## [0.2.0] - 2026-12-24

First published download.

### Added

- A guided first-run setup that checks each step and shows every download before it starts.
- A Setup page that shows what works and when it was checked.
- Hands-free listening, optional Hybrid mode (off by default), and saving of screenshots.
- A single zip to download.

### Changed

- For new installs, job logs no longer hold the text of commands and typing unless you turn it on.
- Brian takes the focus only when you ask for its window.

### Notes

- The app is not signed, so Windows may warn about it.
