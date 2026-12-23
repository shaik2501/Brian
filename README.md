# Brian

Brian is a voice assistant for your Windows PC. You say or type a command. Brian looks at the screen, then clicks and types until the job is done.

Examples:

- "Open Notepad and write a shopping list: milk, bread, eggs."
- "Search the web for the weather in London tomorrow."
- "Open my Downloads folder."
- "Open Gmail and draft a reply to the latest message, but do not send it."

Brian can make mistakes. Watch it while it works.

## What you need

- A Windows PC, 64-bit. Brian is built and tested on Windows 11. Windows 10 has not been tried.
- A microphone, if you want to talk.
- An internet connection.
- Your own free Google Gemini API key.
- Google Chrome or Microsoft Edge, for web tasks.
- A D: drive, for hands-free listening (see "Downloads").
- An NVIDIA graphics card is optional. It makes local speech recognition much faster. Without one, that part runs on the processor and is slower.

## Downloads

Sizes are approximate. Newer versions may differ.

### Step 1: the smallest working setup

With these you can type commands, and hold F9 to talk. Without the Whisper tools below, your voice is sent to Gemini to be turned into text.

| Name | Needed? | What it is for | Size | Link | Where it goes |
|---|---|---|---|---|---|
| Git for Windows | Needed | Downloads Brian's code | 75 MB | https://git-scm.com/downloads/win | Default location |
| Visual Studio Build Tools | Needed | C++ compiler and Windows SDK | Several GB | https://visualstudio.microsoft.com/visual-cpp-build-tools/ | Default location |
| Rust (rustup) | Needed | Builds Brian | 13 MB installer, more after | https://rustup.rs | Default location |
| Gemini API key | Needed | Lets Brian "see" and decide | Nothing to download | https://aistudio.google.com/apikey | Paste into Brian |

### Step 2: recommended (speech on your own PC)

You need both. They are also required for hands-free listening.

| Name | What it is for | Size | Link | Where it goes |
|---|---|---|---|---|
| Whisper, NVIDIA version: `whisper-bin-win-cuda-12.4.0-x64.zip` | Speech to text with an NVIDIA card | 736 MB zip | https://github.com/ggml-org/whisper.cpp/releases/tag/b5907 | Unzip into the Whisper folder |
| Whisper, processor version: `whisper-bin-x64.zip` | Use instead if you have no NVIDIA card | 9 MB zip | Same page | Unzip into the Whisper folder |
| Model: `ggml-large-v3-turbo-q5_0.bin` | The speech model | 574 MB | https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin | Directly in the Whisper folder |

The Whisper folder is `D:\SetUp-files\Whisper` by default. You can use another folder. In Brian, open Settings, then Advanced, and change "Whisper folder". Then restart Brian.

- The model file goes directly in that folder.
- `whisper-server.exe` can be in that folder or in a subfolder, such as `bin\Release`. Keep the other files from the zip next to it.
- Unzip only one of the two versions.
- A large model can be slow on a processor.

### Step 3: optional extras

| Name | What it is for | Size | Link | Where it goes |
|---|---|---|---|---|
| Silero VAD: `silero_vad.onnx` | Needed for hands-free listening | 2 MB | https://github.com/snakers4/silero-vad/raw/master/src/silero_vad/data/silero_vad.onnx | `D:\Brian\tools\silero-vad\` (fixed) |
| ONNX Runtime: `onnxruntime-win-x64-1.32.0.zip` | Needed to run Silero VAD | 97 MB zip | https://github.com/microsoft/onnxruntime/releases | Copy `onnxruntime.dll` next to `brian.exe`, or to `D:\Brian\tools\onnxruntime\` |
| Ollama | Runs the memory model below | 2.1 GB installer | https://ollama.com/download/windows | Default location |
| embeddinggemma | Better memory search (without it, Brian matches by words) | 622 MB | https://ollama.com/library/embeddinggemma | Run `ollama pull embeddinggemma` |
| Everything (portable zip) | Faster file search | 2 MB | https://www.voidtools.com/downloads/ | `everything.exe` in `D:\Brian\tools\everything\` (fixed) |
| ES command line | Needed with Everything | under 1 MB | Same page | `es.exe` in the same folder |

There is also an optional local AI model (`holo3.1-4b`) that looks at the screen on your own PC. It is off by default, needs several GB and a strong graphics card, and is not covered here.

### If your PC has no D: drive

- Typing commands and holding F9 work.
- Whisper works if you put it elsewhere and change "Whisper folder".
- **Hands-free listening will not work.** The Silero model path is fixed to D: and cannot be changed.
- Everything file search is not used. Brian searches folders the slower way.
- Brian's own web browser profile is also fixed to D:, so that browser may fail to start.

## Set up

1. Ask the owner to invite your GitHub account. Accept the invite (email, or https://github.com/shaik2501/Brian/invitations).

2. Install Git, then Visual Studio Build Tools. In the Build Tools installer, tick **Desktop development with C++**. Keep the Windows SDK ticked.

3. Install Rust from https://rustup.rs. Accept the defaults.

4. Close PowerShell and open it again. Check that Rust works. Brian needs Rust 1.95 or newer.

```powershell
rustc --version
```

5. Go to the folder where you want Brian.

```powershell
cd $HOME
```

6. Download the code. GitHub may ask you to sign in.

```powershell
git clone https://github.com/shaik2501/Brian.git
```

7. Open the new folder.

```powershell
cd Brian
```

8. Build Brian. The first build takes a while. There is no ready-made program in the download.

```powershell
cargo build --release
```

9. Run Brian.

```powershell
.\target\release\brian.exe
```

10. Get your own free key. Open https://aistudio.google.com/apikey, sign in, and create an API key. You must be 18 or older.

11. In Brian, open **Settings**, then **General**. Paste the key into "Gemini API key". Click **Test key**.

12. Choose your **Microphone** on the same page.

13. Click **Save**.

## How to use Brian

**Typing.** Type your command in the Brian window and send it.

**Push to talk.** Hold **F9**, speak, then let go. You can change the key in Settings, General, "Talk key".

**Hands-free listening.** Needs Whisper, the Silero VAD file and ONNX Runtime. Press **Start listening**, or tap F9 twice.

- Start each command with "Brian". For example, "Brian, open Notepad."
- If Brian asks a question, you can usually answer without the name.
- To allow a risky action, say "Brian, allow". The name is required.
- To refuse, say "deny".
- To stop listening, say "Brian, end listening".
- Listening also ends after 10 minutes with nothing said to Brian, or when Windows locks or sleeps.

**Stop.** Press **Escape** to stop the current job. Press it twice quickly to stop everything.

**Permission cards.** Before risky actions, such as delete, send or buy, Brian shows a card. Click **Allow once** or **Deny**.

**Closing.** Closing the window only hides Brian. It keeps running near the clock. To quit, right-click its star icon and choose **Quit Brian**.

**Faster steps (optional).** Settings, General, "Watch the screen for faster steps (hybrid)". This is new and off by default.

## Safety and privacy

- With the normal setting, **pictures of your screen and your commands are sent to Google Gemini**.
- On the free tier, Google may use what you send to improve its products. Human reviewers may read it. Google says not to submit sensitive, confidential or personal information. Read the terms: https://ai.google.dev/gemini-api/terms
- **Do not use a free key with confidential or personal things on screen.**
- The terms differ for paid use, and for users in the EEA, Switzerland and the UK. Check them for your case.
- Each person uses their own key. Never share it, email it or commit it to Git.
- The key you paste is saved as plain text in `settings.toml`, next to `brian.exe`. Do not send that file to anyone.
- With Whisper installed, your speech is turned into text on your PC. Without it, your voice is sent to Gemini.
- Memory and logs are kept next to `brian.exe`. The job logs in the `logs` folder include the text of your commands, so look through a log before you send it to anyone. Things Brian remembers may be sent to Gemini as background for a command.
- By default Brian asks before every risky action. Keep it on **Ask every time** (Settings, Permissions). **Bypass permissions** never asks.
- Supervise Brian. It can misread the screen or click the wrong thing.

## Known limits

- The free Gemini tier has limits. Google applies them per project, not per key. See your real limits in Google AI Studio.
- Hybrid mode is new and off by default.
- Pause/play and screenshots of playing video have had little testing.
- Some folders are fixed to D: (see above).

## Common problems

**"No Gemini API key".** Paste your key in Settings, General, and click Save.

**F9 does nothing.** Check that Brian is running (star near the clock). Another program may be using F9. Pick another key in Settings, General. On some laptops you must press Fn with F9.

**Speech is slow.** You may be running Whisper on the processor. Plug in your laptop and check your graphics card is on.

**"I can't listen".** Read the rest of the message. Check the Whisper folder and model file, the Silero VAD file and ONNX Runtime.

**"Waiting for free-tier quota" or "quota exhausted".** You hit the free limit. Wait and try again later.

**The build fails with a linker error.** Install Build Tools with "Desktop development with C++", then open a new PowerShell.

## For developers

Run the tests:

```powershell
cargo test
```

The test `recall_time_with_5000_edges_and_5000_vectors` measures speed. It can fail when the PC is busy running other tests.

Folders:

- `src` - the program
- `docs` - design notes
- `bench` - test scripts and test pages
- `assets` - icon and pictures
- `memory-dev` - separate workspace for the memory feature

This is a private project. No licence file has been added.
