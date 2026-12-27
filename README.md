# Local speech-to-text server

One speech-to-text server for the personal apps on this laptop. An app sends a recording and gets the text back. Everything stays on this computer, and the server runs only when you start it.

| Part | What is used |
|---|---|
| Server | `whisper-server.exe` from whisper.cpp v1.9.2 (Windows x64, CUDA 12.4) |
| Model | `ggml-large-v3-turbo-q5_0.bin`: Whisper large-v3-turbo, compressed |
| Silence detector | `ggml-silero-v6.2.0.bin`: finds the parts with speech, on the processor |
| Hardware | NVIDIA RTX 4050. Uses about 0.9 GB of graphics memory while running |
| Protocol | HTTP, OpenAI transcription format |
| Scripts | `start.bat` opens `start.ps1`, which runs the server and its icon near the clock. `stop.ps1` stops the server |

## Start, stop and check

- **Start:** double-click `start.bat` in this folder, or **Start Whisper** on the desktop. Both do the same. No window stays open. A GlobalSTT icon appears near the clock: orange while starting, green when ready.
- **Stop:** right-click the icon and choose **Exit GlobalSTT**. This stops the server and frees the graphics memory. **Stop Whisper** on the desktop does the same.
- **No icon?** Click the **^** arrow near the clock. To keep the icon in view, drag it next to the clock.
- **Check:** open <http://127.0.0.1:8178/health>. It shows `{"status":"ok"}` when the server is ready.
- **Log:** `D:\Projects\GlobalSTT\server.log`. It is replaced at each start. You can also right-click the icon and choose **Open log**.

The server does not start with Windows. Only programs on this computer can reach it.

## API

`POST http://127.0.0.1:8178/v1/audio/transcriptions`, sent as a multipart form.

| Field | Value |
|---|---|
| `file` | The recording. Required. Tested with 16 kHz mono 16-bit WAV |
| `response_format` | `json` (default) or `verbose_json` |
| `language` | Optional, for example `en` or `ms`. Without it, the language is detected |
| `model` | Any text. The server ignores it |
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

The text starts with a space and has a line break at the end, so apps may want to trim it. A missing or unreadable file gives status 400.

**Silence:** a recording without speech gives an empty text. Without the silence detector, Whisper invents words: two seconds of silence came back as "Thank you."

**Language:** do not send a `language` that differs from the speech. Whisper then translates or garbles it. See [Accuracy](#accuracy).

## Performance

Measured on 2026-12-25 on the RTX 4050 laptop, plugged in, with little else using the graphics card. The recordings were a clear English computer voice. Times are from sending the recording to getting the text.

| Recording | Language detected | `language=en` |
|---|---|---|
| 2 seconds | 0.30 s | 0.17 s |
| 5 seconds | 0.33 s | 0.20 s |
| 17 seconds | 0.47 s | 0.34 s |
| 70 seconds | 1.35 s | 1.21 s |
| 5 seconds, after a 6-second pause | about 0.6 s | about 0.4 s |

The first four rows are the median of 6 requests in a row. The last row is from 3 requests, and is closest to normal use with a voice companion.

- Setting `language` saves about 0.15 seconds. Leave it out if you switch between languages.
- With LM Studio and Elaina open, the times were about the same on 2026-12-26.
- Not measured: on battery, with a game running, or with your own microphone.

## Accuracy

Measured on 2026-12-26 with recordings of real speakers who read sentences aloud, from the [FLEURS](https://huggingface.co/datasets/google/fleurs) dev set. Lower is better. Malay and English count wrong words, Korean counts wrong characters.

| 40 recordings each, current model | Malay | Korean | English |
|---|---|---|---|
| Language detected | 12.6% | 6.1% | 6.7% |
| Request says `language=en` | 64.4% | 128.5% | 6.7% |

| 14 recordings each, correct language given | Malay | Korean | English |
|---|---|---|---|
| `large-v3-turbo-q5_0` (current) | 11.3% | 6.0% | 6.9% |
| `large-v3-q5_0` (full model, 1.1 GB) | 11.3% | 5.7% | 4.7% |

The full model is not better for Malay, and it needs more graphics memory, so Turbo stays. Not measured: Malay and English mixed in one sentence, and noisy rooms.

## Connect Elaina

1. Settings → Providers → transcription group → **OpenAI Compatible**.
2. API key: `local`. The server ignores it, but the field cannot be empty.
3. Base URL: `http://127.0.0.1:8178/v1/`. Keep the last `/`.
4. Settings → Modules → Hearing → **OpenAI Compatible**.
5. Model: `whisper-large-v3-turbo`. The server ignores the name, but the field cannot be empty.
6. Turn on the microphone and select the input mode **Always on**.

## Connect another app

Choose "OpenAI compatible" speech-to-text in the app. Use base URL `http://127.0.0.1:8178/v1` (some apps need a `/` at the end), and any text for the API key and the model.

An app inside WSL or Docker may not reach this address, because the server listens only on Windows' own `127.0.0.1`.

## Change the model

1. Download another `ggml-*.bin` file from <https://huggingface.co/ggerganov/whisper.cpp> into `models`. Names with `.en` understand English only.
2. In `start.ps1`, change the file name in the `$Model` line.
3. Stop and start the server.

Larger models need more graphics memory, which other AI programs on this laptop also use.

## Update whisper.cpp

1. Stop the server and rename `bin` to `bin-old`.
2. From <https://github.com/ggml-org/whisper.cpp/releases>, download a Windows x64 file with `cublas` in its name. Not every release has one.
3. Make a new `bin` folder. Copy `whisper-server.exe` and all the `.dll` files from the zip into it.
4. Start the server and send a test recording. If it works, delete `bin-old`. If not, rename it back to `bin`.

## Problems and fixes

| Problem | What to do |
|---|---|
| Port 8178 is in use | A message names the program that uses it. Close that program, or change `$Port` in `start.ps1` and the address in your apps |
| Not enough graphics memory (the log shows `failed to allocate` or `out of memory`) | Close other AI programs or games, then start again. `nvidia-smi` shows the memory in use |
| Slow, running on the CPU | The log should contain `loaded CUDA backend` and `using CUDA0 backend`. If not, update the NVIDIA driver and check that `ggml-cuda.dll` and the `cu*.dll` files are in `bin` |
| A DLL is missing | Copy all the `.dll` files from the zip into `bin` again. If the name starts with `MSVCP` or `VCRUNTIME`, install the Microsoft Visual C++ Redistributable (x64) |
| Not ready after 60 seconds | Read the end of the log. Exit GlobalSTT before you try again |

## Remove it

1. Right-click the icon and choose **Exit GlobalSTT**.
2. Delete the folder `D:\Projects\GlobalSTT`. This is also the git project folder, so to keep the project, delete only `bin`, `models` and `server.log`.
3. Delete the shortcuts **Start Whisper** and **Stop Whisper** from the desktop.

Nothing else was installed.

## Versions, downloads and hashes

Installed on 2026-12-25. Only the server and its DLLs were kept from the zip. `bin` and `models` are not in git because they are too large: after a fresh clone, download both files again, check the hashes, and put them in those folders.

| File | SHA-256 |
|---|---|
| [whisper-cublas-12.4.0-bin-x64.zip](https://github.com/ggml-org/whisper.cpp/releases/download/v1.9.2/whisper-cublas-12.4.0-bin-x64.zip) (whisper.cpp v1.9.2, 671 MB) | `443110ddaad70d4290ab2e77179e31cf712035bbc4fad56bb4519a90c917b39c` |
| [ggml-silero-v6.2.0.bin](https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v6.2.0.bin) (0.9 MB, installed on 2026-12-26) | `2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987` |
| [ggml-large-v3-turbo-q5_0.bin](https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin) (574 MB) | `394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2` |

More: [server options](https://github.com/ggml-org/whisper.cpp/tree/master/examples/server), [OpenAI format](https://platform.openai.com/docs/api-reference/audio/createTranscription).
