<p align="center">
  <img src="docs/images/logo.png" width="130" alt="The Brian logo: a soft four-pointed star with a round blue face">
</p>

<h1 align="center">Brian</h1>

<p align="center">Say it. Brian does it on your screen.</p>

<p align="center">
  <img src="https://img.shields.io/badge/version-0.2.5-4A459F" alt="Version 0.2.5">
  <img src="https://img.shields.io/badge/Windows-11-4A459F" alt="Windows 11">
  <img src="https://img.shields.io/badge/built%20with-Rust-4A459F" alt="Built with Rust">
  <img src="https://img.shields.io/badge/licence-MIT-4A459F" alt="Licence: MIT">
</p>

<p align="center">
  <a href="https://github.com/shaik2501/Brian/releases/latest"><b>Download latest release</b></a> &nbsp;|&nbsp;
  <a href="#install"><b>Setup guide</b></a> &nbsp;|&nbsp;
  <a href="#safety-and-privacy"><b>Safety and privacy</b></a>
</p>

<p align="center">
  <a href="https://github.com/shaik2501/Brian/releases/download/v0.2.4/brian-trailer.mp4">
    <img src="docs/images/brian-trailer.webp" alt="The Brian trailer, 45 seconds, no sound: Brian finds the Mona Lisa and draws it in Paint with 6,965 strokes in 4 minutes 39 seconds, plans a day, and writes an email that is sent only after you allow it" width="800">
  </a>
</p>

<p align="center">The trailer is an animation around real recordings. Long parts are sped up. <a href="https://github.com/shaik2501/Brian/releases/download/v0.2.4/brian-trailer.mp4">Download it in full quality</a>.</p>

<p align="center">
  <img src="docs/images/home.png" width="880" alt="Brian's Home page: the talk card, the command box, the state of the setup, today's jobs and the last job">
</p>

Brian is a voice assistant for your Windows PC. You say or type a command. Brian looks at the screen, then clicks and types until the job is done. It asks you before risky actions, and you can stop it with one key.

> **Read this first.** With the normal settings, **pictures of your screen and your commands are sent to Google Gemini**. On the free tier Google may use them to improve its products, and **people may review them**. Do not use a free key with confidential or personal things on screen. See [Safety and privacy](#safety-and-privacy).

<p align="center">
  <img src="docs/images/bubble.gif" width="220" alt="The floating bubble: a star that turns into a liquid shape while Brian listens, ripples with speech, and turns back into a star">
  <br>
  <em>The bubble while Brian listens hands-free.</em>
</p>

## Contents

- [What it can do](#what-it-can-do)
- [Draws what it sees](#draws-what-it-sees)
- [Screenshots](#screenshots)
- [What you need](#what-you-need)
- [Install](#install)
- [Talk to Brian](#talk-to-brian)
- [Questions and permission cards](#questions-and-permission-cards)
- [Names heard wrongly](#names-heard-wrongly)
- [Always do this](#always-do-this)
- [Rules](#rules)
- [Memory](#memory)
- [Connectors](#connectors)
- [Skills](#skills)
- [Activity and export](#activity-and-export)
- [Settings, page by page](#settings-page-by-page)
- [Windows, closing and memory use](#windows-closing-and-memory-use)
- [How it works](#how-it-works)
- [Safety and privacy](#safety-and-privacy)
- [Known limits](#known-limits)
- [Troubleshooting](#troubleshooting)
- [Build from source](#build-from-source)
- [Contributing](#contributing)
- [Licence](#licence)

## What it can do

- Open apps, websites, folders and Windows Settings pages.
- Click, type, scroll and press keys in the window it works in.
- Take commands by holding a key, hands-free with its name, or typed.
- Ask you before it deletes, sends, pays, signs in or out, or runs a command.
- Keep your rules, such as "never open WhatsApp".
- Remember what you tell it, on your PC.
- Turn your speech into text on your PC, with Whisper.
- Keep a list of past jobs that you can search and export.

Brian can make mistakes. Watch it while it works.

## Draws what it sees

Show Brian a picture and ask it to draw it. It remembers the picture that is on the screen, opens Paint and paints it stroke by stroke, in colour.

- About 4 to 5 minutes and 6,000 to 7,000 strokes for a painting when you ask for accuracy, shorter otherwise. The result is a brush painting, not a copy.
- It needs the Paint of Windows 11, with an empty canvas.
- It uses your real mouse, so the mouse is busy meanwhile. Touching it pauses the drawing.
- Tested live with one painting, on one PC, at 100% display scaling.

## Screenshots

All pictures show made-up data.

| | |
|---|---|
| <img src="docs/images/first-start.png" alt="First start: the Gemini key step of the setup"><br>First start: add your Gemini key. | <img src="docs/images/setup.png" alt="Setup page with every part marked Working"><br>The Setup page shows what works. |
| <img src="docs/images/home-job.png" alt="Home page listing the steps of a running job"><br>A job as it runs. | <img src="docs/images/permission.png" alt="A card asking to allow or deny pressing Send"><br>Brian asks before it sends. |
| <img src="docs/images/activity.png" alt="Activity page with one job opened to show its steps"><br>Activity, with a job opened. | <img src="docs/images/rules.png" alt="Rules page with the Always do section and two rules"><br>Rules and "Always do". |
| <img src="docs/images/memory.png" alt="Memory page listing remembered facts"><br>What Brian remembers. | <img src="docs/images/voice.png" alt="Voice settings with the microphone and spoken replies"><br>Voice settings. |
| <img src="docs/images/settings.png" alt="General settings page"><br>General settings. | <img src="docs/images/home-dark.png" alt="Home page in the dark theme"><br>Home in the dark theme. |

## What you need

- A 64-bit Windows PC. Brian is built and tested on Windows 11. Windows 10 has not been tried.
- An internet connection.
- Your own free Google Gemini API key.
- A microphone, if you want to talk. You can also type.
- Google Chrome or Microsoft Edge, for web tasks.
- An NVIDIA graphics card is optional. It makes speech recognition much faster.

## Install

```mermaid
flowchart LR
  A[Download and unzip] --> B[Open brian.exe]
  B --> C["Step 1: Gemini key"]
  C --> D["Step 2: Speech"]
  D --> E["Step 3: Microphone"]
  E --> F["Step 4: Hands-free"]
  F --> G["Step 5: Extras"]
  G --> H[Start using Brian]
```

### Download and open

1. Open the [latest release](https://github.com/shaik2501/Brian/releases/latest) and download `Brian-<version>-windows-x64.zip`.
2. Unzip it to a normal folder, such as Documents. Not Program Files.
3. Open `Brian\brian.exe`.
4. Windows may warn you, because the app is not signed. If you trust where you got it, choose "More info", then "Run anyway".
5. Follow the steps on screen. Brian takes no commands until you have finished them.

A ring counts the finished steps. Speech, microphone and hands-free have a "Do this later" button. The key cannot be skipped. A finished step can be opened again. After a restart Brian returns to the step you were on. On the last step, new users get the button "Next: a short guide".

### Step 1: Gemini key (required)

1. Open https://aistudio.google.com/apikey. The "Get a free key" button opens it. You must be 18 or older.
2. Sign in with your Google account and create a key.
3. Paste the key into Brian.
4. Press "Check key".

The check uses one request. The key is saved after the check passes.

### Step 2: Speech

This installs Whisper, which turns your voice into text on your PC.

1. Read what will be downloaded, from where, how big, and into which folder.
2. Change the folder if you want.
3. Press "Install". Nothing is downloaded before that.
4. Wait for Brian to check that speech recognition really answers.

| What | Size | From |
|---|---|---|
| With an NVIDIA card: Whisper and the large turbo model | about 1.3 GB | github.com (ggml-org), huggingface.co |
| Without one: Whisper for the processor and the small English model | about 200 MB | the same |
| Silero voice detector and ONNX Runtime (step 4) | about 100 MB | github.com (snakers4, microsoft) |
| WeSpeaker voice check (Settings, Voice; only if you press Download) | about 27 MB | huggingface.co (Wespeaker) |

The files go into a `tools` folder next to `brian.exe`. If that folder cannot be written to, they go into `%LOCALAPPDATA%\Brian\tools`.

If Windows is missing a runtime, the setup offers [Microsoft's installer](https://aka.ms/vs/17/release/vc_redist.x64.exe).

### Step 3: Microphone

1. Pick a microphone.
2. Press Test and say a few words. Then press Stop.
3. Check that Brian shows what you said.

The test recording stays on your PC and is thrown away.

### Step 4: Hands-free

This installs a small voice detector, and checks it. After it, you can say "Brian" instead of pressing a key.

### Step 5: Extras (optional)

Brian works without them. It links to them and checks them. It does not install them.

- **Faster file search.** Download the portable "Everything" and its command line tool "ES". Put `everything.exe` and `es.exe` into the folder that Brian shows.
- **Better memory.** Install [Ollama](https://ollama.com), then run `ollama pull embeddinggemma` in a terminal (about 620 MB). The check starts Ollama if it is not running.

### After the setup

The **Setup** page in the sidebar shows what works and when it was last checked. When something has its own fix, the main button of that part is the fix. You can also change the key, the speech model and folder, and the microphone there. "Check all" checks everything.

### The short guide

After the setup, a new user sees a short guide, once: how to give a command, how to stop Brian, and some things to try. To read it again, press "Guide" on the Setup page.

<p align="center">
  <img src="docs/images/guide.png" width="640" alt="The short guide, page 1 of 2: how to give a command, how to stay in charge, and examples to try">
</p>

### Gemini keys

Open **Gemini key** on the Setup page. Keys are shown by name and last four characters only.

<details>
<summary>More than one key</summary>

- "Add key" saves a key only after its check passes.
- "Check", "Use this key", "Rename" and "Remove" work on one key. The only key cannot be removed. When you remove the key in use, Brian asks which one to use next.
- A backup key is used if Google refuses the key in use. A reached limit does not switch keys. A backup key does not add more free requests.
- If Google refuses every saved key, Brian says so and shows a button to the key part.
- If no key is saved, Brian also reads the `GEMINI_API_KEY` environment variable.

</details>

### Update or remove

- **Update:** quit Brian, then replace `brian.exe` with the new one. Your settings and data are kept next to it.
- **Remove:** quit Brian and delete its folder. If the downloads went to `%LOCALAPPDATA%\Brian`, delete that too.

## Talk to Brian

There are four ways to give a command.

### Hold the talk key

1. Hold **F9**.
2. Speak.
3. Let go.

You can change the key in Settings, General, "Talk key".

### Hands-free listening

This needs the Speech and Hands-free setup steps.

1. Start listening: tap **F9** twice, or right-click the bubble or the star near the clock and choose "Start listening".
2. Begin each command with "Brian". For example: "Brian, open Notepad."
3. To stop, say "Brian, end listening".

If Brian asks a question, you can usually answer without the name. Listening also ends after 10 minutes with nothing said to Brian, and when Windows locks or sleeps.

**Only listen to my voice.** In Settings, Voice, Brian can learn your voice from 5 short sentences. With the switch on, hands-free listening ignores other people and the TV. Anyone can still say stop or deny, and holding the talk key works for anyone. The check runs on this computer and the recordings are not kept. It stops accidents, but it is not a security lock: a recording of you could fool it.

### The bubble

The bubble is a small floating star. It is off until you turn it on: Settings, Bubble & cursor, "Show the floating Brian bubble", or "Show bubble" in the menu of the star near the clock.

- Click it to open Brian.
- Double-click it to talk without holding a key.
- Right-click it for the menu.
- Drag it where you like.

While hands-free listening is on, the star turns into a liquid shape. It sways while it is quiet and ripples when you speak.

### Type

Type your command in the box on Home and press Run.

### Example commands

- "Open Notepad and write a shopping list: milk, bread, eggs."
- "Search the web for the weather in London tomorrow."
- "Open YouTube and search for lo-fi music."
- "Open my Downloads folder."
- "Open Gmail and draft a reply to the latest message, but do not send it."
- "Scroll down."

Simple commands, such as opening or switching to an app and scrolling, run at once without asking Gemini.

### Correct or stop Brian

- While a job runs, you can hold the talk key and say what to change, such as "no, the other one" or "use Edge instead".
- Press **Escape** to stop the current job.
- Press **Escape** twice quickly to stop everything.
- The "Stop" button on Home does the same as one Escape.

### Spoken replies

Brian can say results and questions out loud. This is off by default. The switch is "Speak replies out loud" in Settings, Voice. It needs the Kokoro voice files, which the setup does not install yet. Without them the switch is greyed out and says why. During a call or a full-screen video, replies are only shown.

## Questions and permission cards

**Permission cards.** Before a risky action, such as delete, send or buy, Brian shows a card.

1. Read what it says.
2. Click "Allow once" or "Deny".

You can also answer by voice:

- Hold the talk key and say "yes", "allow it" or "deny".
- Hands-free: to allow, say "Brian, allow". The name is required. To refuse, say "deny".

An unclear answer never allows.

**Questions.** When Brian needs an answer, it shows the question and its choices. Say the name or the number of a choice, or click it.

## Names heard wrongly

Speech recognition often misspells names. Brian compares what it heard with what is there (Chrome profiles, apps, windows, buttons) and takes the one that sounds like it. If two fit, it asks.

A guess is never permission. Before it sends, pays, deletes or closes something under a name you did not say, the card shows the real name, when Brian can read it.

## Always do this

Say what Brian should do every time. For example:

- "Always use the Work profile in Chrome."
- "Always play music in Spotify."

Brian confirms once. You can see, switch off and delete these on the Rules page. You can also ask "What do you always do?"

| How sure | What |
|---|---|
| Certain: Brian does it itself | The Chrome profile, and which screen to work on. |
| Only tried: Brian usually follows it, but cannot promise | Everything else. |
| Never | A line can not give permission or skip a card. |

## Rules

Rules make Brian stricter. Only you can change them.

1. Open Settings, Rules.
2. Write a rule in "Tell Brian a rule", such as "Never open WhatsApp" or "Ask before sending anything".
3. Press "Add". Brian shows what it will keep.

You can also say "add a rule: never open WhatsApp".

- Rules marked "Always kept" are checked in code before every action.
- Rules marked "Tries to follow" are given to the model. Brian cannot promise them.
- "Try a command against your rules" shows what would happen. Nothing is run.
- A rule never allows something that safety or permissions block.

## Memory

Brian remembers what you tell it and what it did. Memory is kept on your PC. It never allows an action. Memory is on by default.

| Say | What happens |
|---|---|
| "Remember that Alex is on the design team." | Brian saves the fact. |
| "Remember how to do this." | Brian keeps the steps of the last job. |
| "What do you remember?" | Brian tells you. |
| "What did you do yesterday?" | Brian lists past jobs. |
| "Forget ..." | Brian removes it. |

Brian can also learn facts from your own words. Each one shows as "Saved" with an Undo.

To see and delete memory, open Settings, Memory. There are tabs for facts, what you did, how-tos, recent tasks and archived facts. You can search, edit and delete. When a typed command succeeds, Brian keeps its steps as a saved routine and replays them next time.

You can turn off "Remember what we did", "Learn facts from what I say", or memory as a whole.

## Connectors

Connectors give Brian extra tools through the Model Context Protocol (MCP). This is optional.

<details>
<summary>Add a connector</summary>

1. Open Settings, Connectors.
2. Pick a ready one (Firecrawl reads and searches web pages and needs your own key; Windows-MCP adds Windows tools, with the powerful ones off), or add your own: an address, or a program on your computer.
3. Press "Review and add". Read what will run, or where requests will go.
4. Press "Test connection".

Each tool asks first, unless you change that. What a connector answers is information, never instructions. Connector keys are kept encrypted for your Windows user. A connector can send data to its own service, so add only ones you trust.

</details>

## Skills

A skill is your own instructions for one kind of job, such as how you write invoices. It can never allow an action.

<details>
<summary>Write or import a skill</summary>

1. Open Settings, Skills.
2. Press "Write a skill" or "Import a skill".
3. Say when Brian should use it: words in your command, separated by commas.
4. Write what Brian should do or keep in mind.
5. Save.

An imported skill is shown in full before it is saved. Read it first.

</details>

## Activity and export

The **Activity** page lists past jobs.

- Search commands, apps and steps.
- Filter by how a job ended: Done, Stopped, Denied or Failed.
- Open "More details" to see the steps.
- Delete one job, or all of them.
- Press "Export" to save the jobs shown to your Documents folder as PDF, Text, Word or Markdown. PDF needs "Microsoft Print to PDF", which Windows normally has.

## Settings, page by page

### General

| Setting | What it does |
|---|---|
| Appearance | Light, dark, or match Windows. |
| Gemini API key | Change the key. |
| Model | The Gemini model Brian asks. "Load model list" shows what your key can use. |
| Talk key, Stop key | F9 and Escape by default. |
| Which brain looks at the screen | Google Gemini (default), this computer, or Gemini first and then this computer. See below. |
| Gemini limits per minute and per day | Brian waits rather than go over them. |
| Where Brian works | Any screen (default), or always the other screen. |
| Run simple commands instantly | Open, switch and scroll without Gemini. |
| Hybrid mode | Watch the screen for faster steps. New, and off by default. |
| Verify results on this computer | Check before asking Gemini again. |
| Pause when I use Brian's window | Brian waits while you use the window it works in. |
| Use a stronger model when stuck | For a moment, when a step keeps failing. |
| Where speech becomes text | This computer (Whisper) or Google. |
| Most steps, longest job | Brian stops a job that goes on longer. |
| Help with problems | Logs, and what goes into them. |

<details>
<summary>Running the screen model on your own PC</summary>

This is for strong computers only, and it has had little testing. It needs [Ollama](https://ollama.com) with the model that the setup names. In "this computer" mode nothing is sent to Google, but it is slower.

</details>

### Voice

The microphone. "Free memory when idle". Spoken replies, voice, speed and volume.

### Permissions

| Mode | What it does |
|---|---|
| Ask every time (default) | Every risky action asks first. |
| Ask once | Asks the first time. After you allow it, the same kind of action on the same site or app is not asked again. |
| Bypass permissions | Never asks. Risky actions run at once. Escape still stops. Choose it only if you accept that. |

The list of allowed permissions can only be changed with the mouse, never by voice.

### Bubble & cursor

Show or hide the floating bubble. Show or hide Brian's own cursor. "Use my mouse" moves your pointer instead of showing a second one.

### Memory, Rules, Connectors, Skills

See the sections above.

<details>
<summary>Values with no control in the app</summary>

A few values, such as screenshot size, timeouts and the thinking level, can be edited in `settings.toml` while Brian is closed.

</details>

## Windows, closing and memory use

**Your windows.** A job does not bring up, move or resize Brian's own window. Brian never covers your window or a full-screen video without asking. It closes a window or a tab only if your command asked for it, or after you say yes.

**Closing.** Closing Brian's window only hides it. Brian keeps running near the clock. To quit, right-click its star icon and choose "Quit Brian". The helper programs Brian started (speech recognition, Ollama) end with it. Programs it opened for you, and an Ollama that was already running, stay open.

**Memory use.** Speech recognition stays loaded so that it answers fast. When your PC runs low on memory, Brian unloads it only if it can load again quickly, which needs the NVIDIA card. "Free memory when idle" in Settings, Voice unloads it after 10 minutes without use. The Ollama memory model runs on the processor. It loads only when there is enough to search, and unloads after about 90 seconds.

## How it works

```mermaid
flowchart TD
  V[Your voice] --> W[Whisper on your PC turns it into text]
  W --> L[Brian looks at the screen]
  L --> G[Gemini decides the next step]
  G --> S{Safety check}
  S -->|risky| A[Ask you]
  S -->|fine| C[Click or type]
  A -->|allow| C
  A -->|deny| X[Stop]
  C --> L
  G -->|job done| D[Tell you the result]
```

Typed commands start at "Brian looks at the screen". If Whisper is not installed or does not answer, your voice goes to Gemini instead.

## Safety and privacy

- With the normal setting, **pictures of your screen and your commands are sent to Google Gemini**.
- On the free tier, Google may use what you send to improve its products. **Human reviewers may read it.** Google says not to submit sensitive, confidential or personal information. [Read the terms](https://ai.google.dev/gemini-api/terms).
- **Do not use a free key with confidential or personal things on screen.**
- The terms differ for paid use, and for users in the EEA, Switzerland and the UK. Check them for your case.
- Each person uses their own key. Never share it, email it or commit it to Git.
- The keys you paste are saved as **plain text** in `settings.toml`, next to `brian.exe`. Do not send that file to anyone.
- With Whisper installed, your speech is turned into text on your PC. Without it, your voice is sent to Google.
- Memory, activity and logs are kept next to `brian.exe`. Things Brian remembers may be sent to Gemini as background for a command.
- By default the job logs (folder `logs`) hold only how long each command or typed text was. "Write typed commands and typed text into the job logs" and "Write what I say into the log" (Settings, General) are off for new installs. If you used an earlier version of Brian, command logging may still be on.
- Logs can still name apps, windows and buttons. Read a log before you send it to anyone.
- Keep Permissions on "Ask every time". "Bypass permissions" never asks.
- Supervise Brian. It can misread the screen or click the wrong thing.

To report a security problem, see [SECURITY.md](SECURITY.md).

## Known limits

- The free Gemini tier has limits. Google applies them per project, not per key. See your real limits in Google AI Studio.
- Brian has been tested on one Windows 11 PC.
- Speech recognition is set to English. The small model understands English only.
- The app is not signed, so Windows may warn about it.
- Spoken replies need voice files that the setup does not install.
- Drawings have small white gaps and uneven edges. Buttons lying on top of the picture get drawn too.
- Hybrid mode is new and off by default.
- Running the screen model on your own PC has had little testing.
- Pause and play, and screenshots of playing video, have had little testing.

## Troubleshooting

**Windows warns when I open the app.** The app is not signed. Choose "More info", then "Run anyway", if you trust where you got it.

**"Finish the setup first".** Complete the steps on the Home page.

**"No Gemini API key".** Open the Setup page, then Gemini key, and add your key.

**Google does not accept the key.** Copy it again from the key page.

**Google could not be reached.** Check your internet connection, then try again.

**"Brian could not save its settings".** Move Brian to a folder you can write to, not Program Files.

**F9 does nothing.** Check that Brian is running (star near the clock). Another program may be using F9. Pick another key in Settings, General. On some laptops you must press Fn with F9.

**The microphone test hears silence.** Check that the right microphone is picked and not muted. Speak right after you press Test.

**Windows is blocking the microphone.** Turn on microphone access for desktop apps in Windows settings, then test again.

**Speech is slow.** You may be running Whisper on the processor. Plug in your laptop and check that your graphics card is on.

**"I can't listen".** Read the rest of the message. Open the Setup page and check Speech and Hands-free.

**The voice detector did not load.** Windows is usually missing the Microsoft Visual C++ runtime. Use the button that installs it.

**"Waiting for free-tier quota" or "quota exhausted".** You hit the free limit. Wait and try again later.

**Brian stops before the job is done.** It may have reached the most steps or the longest time. See Settings, General.

**The build fails with a linker error.** Install Build Tools with "Desktop development with C++", then open a new PowerShell.

For other problems, open Settings, General, "Help with problems". Use "Copy last job log", read it for private text, and then report it.

## Build from source

You need Git, Visual Studio Build Tools (with "Desktop development with C++" and the Windows SDK) and Rust 1.95 or newer from https://rustup.rs.

```powershell
git clone https://github.com/shaik2501/Brian.git
cd Brian
cargo build --release
.\target\release\brian.exe
```

Tests, packaging and folders are in [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). Changes are listed in [CHANGELOG.md](CHANGELOG.md).

## Contributing

Issues and pull requests are welcome. Never put API keys, `settings.toml`, logs or screenshots with private things in them. For security problems, see [SECURITY.md](SECURITY.md).

## Licence

Brian is open source under the [MIT licence](LICENSE).

The exe contains other people's Rust libraries and fonts, under their own licences: see [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

The setup downloads these from their own sites. They are not part of Brian's download:

| Download | Licence |
|---|---|
| [whisper.cpp](https://github.com/ggml-org/whisper.cpp) | MIT |
| [Whisper speech models](https://huggingface.co/ggerganov/whisper.cpp) | MIT |
| [Silero voice detector](https://github.com/snakers4/silero-vad) | MIT |
| [WeSpeaker voice check](https://huggingface.co/Wespeaker/wespeaker-voxceleb-resnet34) | Apache-2.0 |
| [ONNX Runtime](https://github.com/microsoft/onnxruntime) | MIT |

The voice files for spoken replies are not installed by the setup. Their terms are on the [Kokoro](https://huggingface.co/hexgrad/Kokoro-82M) and [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) pages.
