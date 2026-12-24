# Brian

Brian is a voice assistant for your Windows PC. You say or type a command. Brian looks at the screen, then clicks and types until the job is done.

Examples:

- "Open Notepad and write a shopping list: milk, bread, eggs."
- "Search the web for the weather in London tomorrow."
- "Open my Downloads folder."
- "Open Gmail and draft a reply to the latest message, but do not send it."

Brian can make mistakes. Watch it while it works.

## Download and install

1. Open https://github.com/shaik2501/Brian/releases and download `Brian-<version>-windows-x64.zip`. While the project is private you must be signed in to an account that was invited.
2. Unzip it to a normal folder, such as Documents. Not Program Files.
3. Open `Brian\brian.exe`. Windows may warn you because the app is not signed. If you trust where you got it, choose "More info", then "Run anyway".
4. Follow the steps on screen. Brian takes no commands until you have finished them.

The steps are:

1. **Gemini key** (required). Get a free key at https://aistudio.google.com/apikey, paste it and press "Check key". You must be 18 or older.
2. **Speech.** Brian shows what it will download, from where, how big and into which folder. Nothing starts until you press "Install". Then it checks that speech recognition really answers.
3. **Microphone.** Say a few words and see what Brian heard.
4. **Hands-free.** A small voice detector, installed and checked the same way.
5. **Extras** (optional). Everything for faster file search and Ollama for better memory. Brian links to them and checks them. It does not install them. The memory check starts Ollama if it is not running, as Brian does in use.

The first run is one column. A ring counts the finished steps out of five. Speech, microphone and hands-free have a "Do this later" button, and such a step shows "Skipped for now". The key cannot be skipped. A finished step can be opened again, and after a restart Brian returns to the step you were on. "Start using Brian" is on the last step.

After that, the **Setup** page in the sidebar shows what works and when it was last checked. When something has its own fix, the main button of that part is the fix. The voice says "Working" only after "Check voice" or "Check all": the engine makes one word without playing it. An optional part you never set up is not counted. There you can also change the speech model and folder, and the microphone.

## Gemini keys

Open **Gemini key** on the Setup page. Keys are shown by name and last four characters only.

- **Add key** saves a key only after its check passes.
- **Check**, **Use this key**, **Rename** and **Remove** work on one key. The only key cannot be removed. When you remove the key in use, Brian asks which one to use next.
- A backup key is used if the key in use is refused by Google. A reached limit does not switch keys, and a backup key does not add more free requests.
- If Google refuses every saved key, Brian says so and shows a button to the key part.

## Activity

The **Activity** page lists past jobs. Search them, or filter by how they ended. **Export** saves the jobs shown to your Documents folder as PDF, Text, Word or Markdown. PDF needs "Microsoft Print to PDF", which Windows normally has.

A few rarely needed values, such as screenshot size, timeouts, the speech folder's file names and the thinking level, have no control in the app. They can be edited in `settings.toml` while Brian is closed.

## What you need

- A Windows PC, 64-bit. Brian is built and tested on Windows 11. Windows 10 has not been tried.
- A microphone, if you want to talk.
- An internet connection.
- Your own free Google Gemini API key.
- Google Chrome or Microsoft Edge, for web tasks.
- An NVIDIA graphics card is optional. It makes local speech recognition much faster.

## What gets downloaded

The setup downloads these when you press "Install". Sizes are approximate.

| What | Size | From |
|---|---|---|
| Whisper for NVIDIA cards, with the large turbo model | 1.3 GB | github.com (ggml-org), huggingface.co |
| Without an NVIDIA card: Whisper for the processor, with the small English model | 200 MB | the same |
| Silero voice detector and ONNX Runtime | 100 MB | github.com (snakers4, microsoft) |

They go into a `tools` folder next to `brian.exe`. If that folder cannot be written to, into `%LOCALAPPDATA%\Brian\tools`. You can change the folder on the speech step.

If a speech program says Windows is missing a runtime, the setup offers Microsoft's installer (https://aka.ms/vs/17/release/vc_redist.x64.exe).

## How to use Brian

**Typing.** Type your command in the Brian window and send it.

**Push to talk.** Hold **F9**, speak, then let go. You can change the key in Settings, General, "Talk key".

**Hands-free listening.** Needs Whisper, the Silero VAD file and ONNX Runtime. Press **Start listening**, or tap F9 twice. While it is on, the bubble turns into a liquid bubble: it sways gently while it is quiet and ripples when you speak. The star comes back when listening ends.

- Start each command with "Brian". For example, "Brian, open Notepad."
- If Brian asks a question, you can usually answer without the name.
- To allow a risky action, say "Brian, allow". The name is required.
- To refuse, say "deny".
- To stop listening, say "Brian, end listening".
- Listening also ends after 10 minutes with nothing said to Brian, or when Windows locks or sleeps.

**Names heard wrongly.** Speech recognition often misspells names. Brian compares what it heard with what is there (Chrome profiles, apps, windows, buttons) and takes the one that sounds like it. If two fit, it asks. A guess is never permission: before it sends, pays, deletes or closes something under a name you did not say, the card shows the real name, when Brian can read it.

**Always do this.** Say what Brian should do every time, such as "always use the Robin profile in Chrome" or "always play music in Spotify". Brian confirms once. You can see, switch off and delete these on the Rules page, or say "what do you always do".

- Certain: the Chrome profile, and which screen to work on. Brian does these itself.
- Only tried: everything else. Brian reads the line along with your command and usually follows it, but it cannot promise.
- Never: a line cannot give permission or skip a card.

**Stop.** Press **Escape** to stop the current job. Press it twice quickly to stop everything.

**Permission cards.** Before risky actions, such as delete, send or buy, Brian shows a card. Click **Allow once** or **Deny**.

**Questions.** When Brian needs an answer, the question and its choices stay in the bubble's box until you answer.

**Your windows.** A job does not bring up, move or resize Brian's own window. Brian closes a window or a tab only if your command asked for it, or after you say yes.

**Closing.** Closing Brian's window only hides Brian. It keeps running near the clock. To quit, right-click its star icon and choose **Quit Brian**. The helper programs Brian started (speech recognition, Ollama) end with it. Programs it opened for you, and an Ollama that was already running, stay open.

**Memory.** Speech recognition stays loaded so that it answers fast. When your PC runs low on memory, Brian unloads it only if it can load again quickly, which needs the NVIDIA card. Settings > Voice, "Free memory when idle" unloads it after 10 minutes without use. The Ollama memory model runs on the processor, loads only when there is enough to search, and unloads after about 90 seconds. Right after that, a search uses keywords only while it loads.

**Faster steps (optional).** Settings, General, "Hybrid mode: watch the screen for faster steps". This is new and off by default.

## Spoken replies

Brian can say results, questions and permission questions out loud. This is off by default: the switch is "Speak replies out loud" in Settings > Voice, or the Voice switch on Home. Everything is still shown as text.

It needs the Kokoro voice files, which the setup does not install yet. Without them the switch is greyed out and says why. During a call or a full-screen video, replies are only shown.

## Safety and privacy

- With the normal setting, **pictures of your screen and your commands are sent to Google Gemini**.
- On the free tier, Google may use what you send to improve its products. Human reviewers may read it. Google says not to submit sensitive, confidential or personal information. Read the terms: https://ai.google.dev/gemini-api/terms
- **Do not use a free key with confidential or personal things on screen.**
- The terms differ for paid use, and for users in the EEA, Switzerland and the UK. Check them for your case.
- Each person uses their own key. Never share it, email it or commit it to Git.
- The keys you paste are saved as plain text in `settings.toml`, next to `brian.exe`. Do not send that file to anyone.
- With Whisper installed, your speech is turned into text on your PC. Without it, your voice is sent to Gemini.
- Memory and logs are kept next to `brian.exe`. The job logs in the `logs` folder hold only how long each command or typed text was, unless you turn on "Write typed commands and typed text into the job logs" or "Write what I say into the log" (both in Settings > General, "Help with problems"). Both are off for new installs. If you used Brian before this setting existed, command logging stays on. Logs can still name apps, windows and buttons, so look through a log before you send it to anyone. Things Brian remembers may be sent to Gemini as background for a command.
- By default Brian asks before every risky action. Keep it on **Ask every time** (Settings, Permissions). **Bypass permissions** never asks.
- Supervise Brian. It can misread the screen or click the wrong thing.

## Known limits

- The free Gemini tier has limits. Google applies them per project, not per key. See your real limits in Google AI Studio.
- Hybrid mode is new and off by default.
- Pause/play and screenshots of playing video have had little testing.
- The app is not signed, so Windows may warn about it.

## Common problems

**"Finish the setup first".** Complete the steps on the Home page.

**"No Gemini API key".** Open the Setup page, then Gemini key, and add your key.

**F9 does nothing.** Check that Brian is running (star near the clock). Another program may be using F9. Pick another key in Settings, General. On some laptops you must press Fn with F9.

**Speech is slow.** You may be running Whisper on the processor. Plug in your laptop and check your graphics card is on.

**"I can't listen".** Read the rest of the message. Open the Setup page and check Speech and Hands-free.

**"Waiting for free-tier quota" or "quota exhausted".** You hit the free limit. Wait and try again later.

**The build fails with a linker error.** Install Build Tools with "Desktop development with C++", then open a new PowerShell.

## For developers

To build from source you need Git, Visual Studio Build Tools (with "Desktop development with C++" and the Windows SDK) and Rust 1.95 or newer from https://rustup.rs.

```powershell
git clone https://github.com/shaik2501/Brian.git
cd Brian
cargo build --release
.\target\release\brian.exe
```

To make the release zip:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\package.ps1
```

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
