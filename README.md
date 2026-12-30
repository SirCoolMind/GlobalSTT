# Local speech-to-text server

One speech-to-text server for the personal apps on this laptop. An app sends a recording and gets the text back. Everything stays on this computer, and the server runs only when you start it.

It has two engines. **TinyASR is the default.** Both use the same address and format, so apps need no change when you switch.

| | TinyASR (default) | Whisper |
|---|---|---|
| Best for | Malay, and Malay mixed with English | English, and languages that TinyASR does not have here |
| Languages | English, Malay, Korean. On request also Indonesian, Spanish, Italian, Portuguese | About 100 |
| Runs on | The processor, with about 0.2 GB of memory | The RTX 4050, with about 0.9 GB of graphics memory |
| Model name | `tinyasr` | `whisper-large-v3-turbo` |
| Program | Telegram's [TinyASR](https://github.com/dkaraush/tinyasr), built into `globalstt-server` | `whisper-server.exe` from whisper.cpp v1.9.2 (CUDA 12.4) |
| Model files | One pack of about 40 MB for each group of languages | `ggml-large-v3-turbo-q5_0.bin` |

`globalstt-server`, a small Rust server in this project, answers the apps. It runs one engine at a time, and starts Whisper as a helper only when it is needed. `start.bat` opens `start.ps1`, which runs the server and its icon near the clock. `stop.ps1` stops it.

## Start, stop and check

- **Start:** double-click `start.bat` in this folder, or **Start GlobalSTT** on the desktop. Both do the same. No window stays open. A GlobalSTT icon appears near the clock: orange while starting, green when ready.
- **Stop:** right-click the icon and choose **Exit GlobalSTT**. This stops the server and frees its memory. **Stop GlobalSTT** on the desktop does the same.
- **Change the engine:** right-click the icon and choose **Use Whisper** or **Use TinyASR**. An app can also do it, see [Choose the engine from an app](#choose-the-engine-from-an-app). The icon shows which one runs. The next start uses TinyASR again. To change that, edit the `$Default` line in `start.ps1`.
- **No icon?** Click the **^** arrow near the clock. To keep the icon in view, drag it next to the clock.
- **Check:** open <http://127.0.0.1:8178/health>. It shows `"status":"ok"` when the server is ready.
- **Log:** `D:\Projects\GlobalSTT\server.log`. It is replaced at each start. You can also right-click the icon and choose **Open log**.

The server does not start with Windows. Only programs on this computer can reach it.

## API

`POST http://127.0.0.1:8178/v1/audio/transcriptions`, sent as a multipart form.

| Field | Value |
|---|---|
| `file` | The recording. Required. Tested with 16 kHz mono 16-bit WAV |
| `response_format` | `json` (default) or `verbose_json` |
| `language` | Optional, for example `en` or `ms`. Without it, the language is detected. TinyASR answers 400 for a language that it does not have |
| `model` | `tinyasr` or `whisper-large-v3-turbo` uses that engine. With any other text, the engine that runs is used |
| `timestamp_granularities[]` | Accepted, but not needed. `verbose_json` always has segments and words |

No API key is needed. If an app sends one, it is ignored.

Example, in PowerShell (use `curl.exe`, not `curl`):

```powershell
curl.exe http://127.0.0.1:8178/v1/audio/transcriptions -F "file=@C:\path\to\speech.wav" -F model=whisper -F response_format=json
```

Answer with `json`:

```json
{"text":" The quick brown fox jumps over the lazy dog.\n"}
```

Answer with `verbose_json` (shortened):

```json
{
  "task": "transcribe",
  "language": "english",
  "duration": 7.07,
  "text": " The quick brown fox jumps over the lazy dog.\n",
  "segments": [
    {
      "id": 0,
      "text": " The quick brown fox jumps over the lazy dog.",
      "start": 0.0,
      "end": 2.54,
      "avg_logprob": -0.012,
      "no_speech_prob": 0.0,
      "words": [{ "word": " The", "start": 0.12, "end": 0.2, "probability": 0.91 }]
    }
  ]
}
```

With Whisper, the text starts with a space and has a line break at the end, so apps may want to trim it. The `avg_logprob` scores of the two engines are not on the same scale. In the tests, TinyASR gave -0.2 for clear speech and -1.2 for the worst. A missing or unreadable file gives status 400.

**Silence:** a recording without speech gives an empty text. Without its silence detector, Whisper invents words: two seconds of silence came back as "Thank you."

### Choose the engine from an app

`GET http://127.0.0.1:8178/v1/models` lists the installed engines in the OpenAI format, with `name`, `description` and `active` (true for the one that runs).

If a request names the other engine, the server changes to it, then answers. Changing to Whisper adds about 1.5 seconds, the first time about 3. Changing to TinyASR adds about 0.7 seconds. The last request wins, also over the menu of the icon. Other requests wait, so apps that keep asking for different engines slow each other down. If the change fails, the answer is an error with status 500, and the old engine keeps running.

`/health` answers 503 during a change.

**Language:** do not send a `language` that differs from the speech. Whisper then translates or garbles it, and TinyASR gives nonsense. For Malay mixed with English, send `ms` or nothing, never `en`.

## Performance and accuracy

Measured on 2026-12-30 on the RTX 4050 laptop, with recordings of real people. The engine detected the language. "Wrong" counts words, and for Korean it counts characters. Lower is better. The time is for a typical recording of the group.

| Speech | Recordings | TinyASR wrong | Whisper wrong | TinyASR time | Whisper time |
|---|---|---|---|---|---|
| Malay mixed with English, parliament | 24 | **7.3%** | 12.0% | 0.38 s | 0.61 s |
| Malay mixed with English, casual talk | 26 | **29.1%** | 32.3% | 0.20 s | 0.51 s |
| Malay, parliament | 40 | **7.2%** | 12.1% | 0.34 s | 0.61 s |
| Malay, read aloud | 40 | **9.1%** | 10.5% | 0.31 s | 0.59 s |
| Korean, read aloud | 40 | 3.8% | 3.9% | 0.49 s | 0.64 s |
| English, read aloud | 40 | 7.2% | **6.5%** | 0.15 s | 0.54 s |
| English, audiobooks | 73 | 8.3% | **4.6%** | 0.17 s | 0.50 s |

- Only the differences in "Malay, parliament" and "English, audiobooks" are certain. The others can be chance, because the groups are small.
- TinyASR's rule for choosing between Malay and English was set with these same recordings. Its mixed results can be a little too good.
- The times of the two engines are from separate runs. With the processor busy, TinyASR took up to 0.35 s longer, and was then slower than Whisper for Korean.
- For a long recording of 70 seconds, Whisper is faster: 1.4 s against about 2 s.
- Whisper's full model `large-v3-q5_0` was not better than Turbo for Malay in a test on 2026-12-26.
- Not measured: your own voice, noisy rooms, Korean mixed with other languages, and battery power.

The recordings are from the [FLEURS](https://huggingface.co/datasets/google/fleurs) dev set, the Malaysian Hansard set of [Speech-Benchmark](https://huggingface.co/datasets/mesolitica/Speech-Benchmark), a [Malay conversation corpus](https://huggingface.co/datasets/malaysia-ai/malay-conversational-speech-corpus), and LibriSpeech.

## Connect Elaina

1. Settings → Providers → transcription group → **OpenAI Compatible**.
2. API key: `local`. The server ignores it, but the field cannot be empty.
3. Base URL: `http://127.0.0.1:8178/v1/`. Keep the last `/`.
4. Settings → Modules → Hearing → **OpenAI Compatible**.
5. Model: `tinyasr`. The name chooses the engine, so `whisper-large-v3-turbo` changes to Whisper.
6. Turn on the microphone and select the input mode **Always on**.

## Connect another app

Choose "OpenAI compatible" speech-to-text in the app. Use base URL `http://127.0.0.1:8178/v1` (some apps need a `/` at the end), and any text for the API key. For the model, use a name from the table above, or any other text for the engine that runs.

An app inside WSL or Docker may not reach this address, because the server listens only on Windows' own `127.0.0.1`.

## Change the Whisper model

1. Download another `ggml-*.bin` file from <https://huggingface.co/ggerganov/whisper.cpp> into `models`. Names with `.en` understand English only.
2. In `tinyasr-server\src\whisper.rs`, change the file name in the `MODEL` line.
3. Stop the server, build it again (see below), and start it.

Larger models need more graphics memory, which other AI programs on this laptop also use.

## Update whisper.cpp

1. Stop the server and rename `bin` to `bin-old`.
2. From <https://github.com/ggml-org/whisper.cpp/releases>, download a Windows x64 file with `cublas` in its name. Not every release has one.
3. Make a new `bin` folder. Copy `whisper-server.exe` and all the `.dll` files from the zip into it.
4. Start the server and send a test recording. If it works, delete `bin-old`. If not, rename it back to `bin`.

## Build the server or update TinyASR

You need [Rust](https://rustup.rs). Stop the server first.

```powershell
cargo build --release --manifest-path D:\Projects\GlobalSTT\tinyasr-server\Cargo.toml
```

To add a language, download its pack from [the TinyASR models](https://github.com/dkaraush/tinyasr/tree/main/models), unpack the `.gz` into `models\tinyasr`, and add it to the lists in `tinyasr-server\src\speech.rs` and `engines.rs`. The library source in `tinyasr-server\vendor` is a copy with one small change, which `GLOBALSTT-CHANGES.md` describes.

## Problems and fixes

| Problem | What to do |
|---|---|
| Port 8178 is in use | A message names the program that uses it. Close that program, or change `$Port` in `start.ps1` and the address in your apps |
| Not enough graphics memory (the log shows `failed to allocate` or `out of memory`) | Close other AI programs or games, then start again. `nvidia-smi` shows the memory in use |
| Whisper is slow, running on the CPU | The log should contain `loaded CUDA backend` and `using CUDA0 backend`. If not, update the NVIDIA driver and check that `ggml-cuda.dll` and the `cu*.dll` files are in `bin` |
| A DLL is missing | Copy all the `.dll` files from the zip into `bin` again. If the name starts with `MSVCP` or `VCRUNTIME`, install the Microsoft Visual C++ Redistributable (x64) |
| Whisper crashes at the first recording | whisper.cpp v1.9.2 does this when that recording has no speech and the app asks for `verbose_json`. The server prevents it: it sends `warmup.wav` to Whisper first. If Whisper still stops, the server starts it again |
| `globalstt-server.exe` is missing | Build it, see above |
| Not ready after 60 seconds | Read the end of the log. Exit GlobalSTT before you try again |

## Remove it

1. Right-click the icon and choose **Exit GlobalSTT**.
2. Delete the folder `D:\Projects\GlobalSTT`. This is also the git project folder, so to keep the project, delete only `bin`, `models`, `experiments`, `tinyasr-server\target` and `server.log`.
3. Delete the shortcuts **Start GlobalSTT** and **Stop GlobalSTT** from the desktop.

Nothing else was installed.

## Versions, downloads and hashes

Installed on 2026-12-25. Only the server and its DLLs were kept from the zip. `bin` and `models` are not in git because they are too large: after a fresh clone, download the files again, check the hashes, and put them in those folders. Unpack the TinyASR files (`.gz`) into `models\tinyasr`, and build the server.

| File | SHA-256 |
|---|---|
| [whisper-cublas-12.4.0-bin-x64.zip](https://github.com/ggml-org/whisper.cpp/releases/download/v1.9.2/whisper-cublas-12.4.0-bin-x64.zip) (whisper.cpp v1.9.2, 671 MB) | `443110ddaad70d4290ab2e77179e31cf712035bbc4fad56bb4519a90c917b39c` |
| [ggml-silero-v6.2.0.bin](https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v6.2.0.bin) (0.9 MB, installed on 2026-12-26) | `2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987` |
| [ggml-large-v3-turbo-q5_0.bin](https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin) (574 MB) | `394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2` |
| [en-es-it-pt.tzf.gz](https://github.com/dkaraush/tinyasr/raw/c2e03f26442ab2e4b9e14c3919a85eede2f86d84/models/en-es-it-pt.tzf.gz) (TinyASR, installed on 2026-12-30) | `7f2dcfcf16abd076769291aff538afa48ae08697c1ec69b90c7b9896f28b2e20` |
| [id-ms.tzf.gz](https://github.com/dkaraush/tinyasr/raw/c2e03f26442ab2e4b9e14c3919a85eede2f86d84/models/id-ms.tzf.gz) (TinyASR, installed on 2026-12-30) | `6182c427226c7ac59e92690fb86cde8414eba8ecb41af1d048bfb19d0e552756` |
| [ko.tzf.gz](https://github.com/dkaraush/tinyasr/raw/c2e03f26442ab2e4b9e14c3919a85eede2f86d84/models/ko.tzf.gz) (TinyASR, installed on 2026-12-30) | `90628502ceb88b0d06f7d47a0d01f2a2c5be7ff5df940050c8a58837396a24f0` |
| [silero_vad.onnx.gz](https://github.com/dkaraush/tinyasr/raw/c2e03f26442ab2e4b9e14c3919a85eede2f86d84/models/silero_vad.onnx.gz) (TinyASR, installed on 2026-12-30) | `4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13` |
| [tinylid.bin.gz](https://github.com/dkaraush/tinyasr/raw/c2e03f26442ab2e4b9e14c3919a85eede2f86d84/models/tinylid.bin.gz) (TinyASR, installed on 2026-12-30) | `3c5a84e8ef21c8245f07a9fe1f3ea2c0bf1366b2a2db7ecc26668d491ecf8e79` |

More: [server options](https://github.com/ggml-org/whisper.cpp/tree/master/examples/server), [OpenAI format](https://platform.openai.com/docs/api-reference/audio/createTranscription).
