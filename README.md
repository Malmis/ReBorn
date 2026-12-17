# ReBorn-338

En native desktop-synthesizer, trummaskin och tracker i **Rust**, inspirerad av **Propellerhead ReBirth RB-338** med ett modernt mörkt 3-zons gränssnitt. Byggd med `cpal` (WASAPI) för låg latens i realtid och `eframe`/`egui` med glödande bågrattar (`arc_knob`).

---

## Funktioner

### Modernt 3-zons arbetsflöde
- **Topprad & 4 färgkodade maskinkort (`303 A` orange, `303 B` gul, `808` magenta, `909` sand)**:
  - Direkt kontroll över modellval, **Mute (`M`)**, **Solo (`S`)**, pattern-stegning (`< A1 >`), 16-stegs mini-LEDs, `LEVEL`/`PAN`/`DELAY`-rattar och `DIST`/`PCF`/`DLY`-sends.
  - Digitala displayer för **SHUFFLE**, **TEMPO**, **POSITION**, `PATTERN`/`SONG`-väljare, `PLAY`/`STOP`/`REC`, `LINK`/`INDEP` samt `FILE`- och `MIDI`-menyer med grön MIDI-LED.
- **Huvudpanel med 4 flikar**:
  - **`EDIT`**: Rymlig redigerare för den valda maskinen med stora bågrattar + 5×16-matris (Note, Up, Down, Accent, Slide) för syntar eller 8 rattar + 9×16-matris för trummaskiner.
  - **`TRACKER`**: Färgkodad 4-kanals tracker med live mini-visualiserare och direkta **`DIST`/`PCF`/`DLY`**-effektknappar ovanför varje kanal, färgpunkter för 808/909, QWERTY- och MIDI-keyboardinmatning samt egen **`.wav` / `.flac` / `.xi` (FastTracker II)**-sampler per kanal.
  - **`SONG`**: 4-spårs horisontellt arrangemangsnät med klickbara färgkodade pattern-block per takt.
  - **`MODULES`**: Inbyggd **Renoise (`.rns` & `.xrns`)**-editor med klassiska realtids **Tracker-effekter** (`0xy` Arpeggio, `1xx`/`2xx` Pitch Slide, `4xy` Vibrato, `Axy` Vol Slide, `Cxx` Volym, `E0x` Retrig), **Commodore 64 `.sid` (PSID/RSID)**-spelare (äkta `mos6510` CPU + `mos6581` SID-chip med subtunes, live 3-rösters monitor och 1-klicks **`.SID -> Redigerbar 3-spårs Tracker`**-konvertering!) samt modulspelare för `.mid`, `.xm`, `.mod`, `.s3m`, `.it` och `.dw`. Varje kanal (`CH01–CH16`) kan även **kopplas direkt till ReBorn-modulerna (`303 A`, `303 B`, `808`, `909`)** (antingen per kanal via `SMP`/`303 A`/`303 B`/`808`/`909`-knappen eller med ett klick på **`Link -> ReBorn`**) så att dina synt- och trummoduler används som live-instrument i trackerlåten med alla rattar och effekter!
  - **`VISUAL`**: Realtids **Ljudvisualiserare** med nollgenomgångstriggat **Oscilloskop / Vågform**, **32-bands FFT Spektrumanalysator** (med peak-hold), rullande **Spektrogram** (värmekarta), samt **4-kanals live-vågformer** för `303 A`, `303 B`, `808` och `909` (plus statisk ljudvågform i `EDIT` och i **`Bläddra & Provlyssna`**-ljudbläddraren!).
- **PATTERNS-kolumn (mitten-höger)**: 4 staplade `A1–B4`-matriser för snabb växling, plus **`GENERATE`** (slumpgenerator för acid-bas & trumkomp), **`IMPORT MIDI`**, **`COPY`**, **`PASTE`** och **`CLEAR`**.
- **FX & MASTER-kolumn (längst till höger)**: `DELAY`, `DIST`, `PCF`, `COMP` (med grön GR-mätare), `REVERB`, `MOD FX`, `VST2` samt `MASTER` med 4-kanals + L/R VU-mätare.

### 4 utbytbara hårdvarumoduler (klassisk RB-338-uppsättning som standard)
- **2× Synt-platser (standard: `TB-303` + `TB-303`)** — byt fritt direkt på modulen mellan:
  - **TB-303**: Saw/Square + 4-pols resonant acid-filter, Slide & Accent
  - **SH-101**: Saw/PWM + sub-oscillator (`-1` oktav)
  - **MINIMOOG**: 3 fetstämda oscillatorer + varm mättnad
  - **JUNO-106**: Klassiska house/techno-ackordstabs + chorus-shimmer
  - **FM-DX**: 2-operatörs FM-syntes för rave-bas och metalliska klockor
  - **SID-6581**: Commodore 64 SID-klang (PWM-puls, rå 8-bitars sågtand & ringmodulation)
- **2× Trummaskins-platser (standard: `TR-808` + `TR-909`)** — byt fritt direkt på modulen mellan:
  - **TR-808**, **TR-909**, **TR-606** (Drumatix), **TR-707** (inkl. cowbell) och **CR-78** (vintage analog rytmbox)

### Mixer & Effektrack
- **MIX-strip per maskin**: Vertikal volymregel (`VOL`), **Mute (`M`)**, **Solo (`S`)** samt effekt-sends (**DIST**, **PCF**, **DELAY**).
- **MASTER**: Vertikal master-regel med dubbla 12-segments LED-VU-mätare.
- **PCF (Pattern Controlled Filter)**: Valbart Bandpass (`BP`) eller Lowpass (`LP`) med vertikala **FREQ**- och **Q**-reglar.
- **DELAY**: Tempo/ms-delay med röd LED-display, **TIME**, **F.BACK** och **LEVEL**.
- **DIST**: Overdrive/waveshaper med **AMOUNT** och **SHAPE**.
- **COMP (Master Compressor)**: På/av-knapp med röd LED, **RATIO**, **THRES** samt realtids **GR** (Gain Reduction)-mätare.
- **REVERB**: Hall-reverb med på/av-LED, **SIZE** och **MIX** (av som standard).
- **MOD FX**: Valbar **CHOR** (Chorus), **PHAS** (Phaser) eller **CRUSH** (Bitcrusher) med på/av-LED, **DEPTH** och **RATE** (av som standard).
- **VST2 SLOT (`.dll`)**: Ladda valfri 64-bitars VST2 effekt- eller synt-plugin direkt i racket med Bypass-LED, **MIX**-ratt, **GUI**-knapp (öppnar pluginens eget Win32-fönster), **Params**-fönster för alla parametrar samt live MIDI-vidarebefordran.

### Patterns, Song Mode & Automation
- **8 pattern-platser (`A1–A4`, `B1–B4`)** med ett förprogrammerat acid/techno-mönster på `A1`.
- **INDEP / LINK-läge**:
  - **INDEP**: Varje maskin kan spela sitt eget fristående pattern (t.ex. 303 #1 på `A1` och 909 på `B2`), med individuella rattlägen per pattern.
  - **LINK**: Alla 4 maskiner följer samma pattern tillsammans.
- **Copy / Paste / Clear**: Kopiera hela patternet (inkl. reglagelägen) i toppmenyn, eller kopiera en enskild maskin via respektive moduls `Copy`/`Paste`.
- **Song Mode & Live-inspelning (`REC`)**:
  - Tryck **REC** för att spela in dina pattern-byten **och** alla realtidsrörelser på rattar, volymer, mutes och effekter.
  - När du trycker **STOP** återställs reglagen automatiskt till startläget och programmet växlar till **SONG**-läge.
  - Tryck **PLAY** i **SONG**-läge så spelas hela låten upp medan rattarna vrider sig själva i realtid.
- **Reset reglage**: Återställer alla rattar, volymer och effekter till ursprungsläge.

### Filstöd, Tracker, Renoise (.xrns), WAV-export & MIDI
- **Inbyggd Tracker (`RACK` / `TRACKER`-vy)**:
  - **REBORN 4-CH TRACKER**: Klassisk vertikal Renoise/ProTracker-vy (`00–0F`) för att live-redigera alla 4 ReBorn-maskiner med **Renoise-tangentbordsinmatning** (`Z–M` / `Q–U` för piano-noter, `1–8` för trumslag, piltangenter, `Del`, `EDIT ON/OFF`, `STEP 0–4`, `OCT -1/0/+1`) samt **ljudpanel per kanal** (byt synt/trummaskin, skruva filter/volym, och ladda egna **`.wav`/`.flac`-samplingar** direkt på `CH01–CH04`).
  - **Renoise (`.xrns`) & Tracker-spelare (`.xm`, `.mod`, `.s3m`, `.it`, `.sid`, `.dw`)**: Öppna och spela upp både samplingsbaserade **Renoise `.xrns`**-filer (ZIP + `Song.xml` + FLAC/WAV-samplingar) och klassiska tracker-moduler i stereo med rullande flerkanals pattern-vy och klickbar seek-funktion.
  - **Export XRNS**: Exportera dina ReBorn-patterns tillsammans med syntetiserade WAV-samplingar direkt som en giltig **Renoise `.xrns`**-fil för vidare redigering i Renoise!
- **`.reborn` / `.json`**: Sparar och öppnar hela projektet förlustfritt (alla 8 patterns, reglagelägen, inspelad låt och automation).
- **`.rbs` (Propellerhead ReBirth)**: Importstöd för både **ReBirth 2.x** (`CAT ` / `RB40` IFF-format) och **ReBirth 1.x** (`MThd` MIDI/SysEx).
- **`.flp` (Fruity Loops / FL Studio)**: Importstöd som läser `FLhd`/`FLdt` binärformat (titel, BPM, PPQ och Piano Roll-noter) rakt in i ReBorn-patterns.
- **Export WAV & MP3 (Rack + Tracker/SID/XM/MOD)**: Offline-renderar både din inspelade ReBorn-låt/pattern (via `FILE`-menyn) **och** valfri öppen **`.sid` / `.xm` / `.mod` / `.s3m` / `.it` / `.mid` / `.xrns`**-låt direkt från **`MODULES`** (inklusive länkade ReBorn-moduler och tracker-FX!) till 16-bitars 44,1 kHz stereo **`.wav`** eller 320 kbps stereo **`.mp3`** (inbyggd LAME-kodare med ID3-taggar).
- **MIDI-stöd (`MIDI`-menyn + grön MIDI-LED + `.mid` import/export)**:
  - **Live MIDI-inmatning**: Spela **TB-303 #1** (Ch 1), **TB-303 #2** (Ch 2), **TR-808 / TR-909** (Ch 10) och laddade **VST2-syntar** direkt med MIDI-keyboard.
  - **MIDI-inmatning i Tracker**: Med `EDIT: ON` i både **REBORN 4-CH TRACKER** och **RENOISE (`.XRNS`)**-editorn skrivs noter från ditt MIDI-keyboard direkt in vid markören och stegar automatiskt med `STEP`!
  - **MIDI CC**: `CC 74` (Cutoff), `CC 71` (Reso), `CC 1` (EnvMod), `CC 75` (Decay), `CC 7` (Master Vol), `CC 91` (Delay Level), `CC 93` (Distortion Amount).
  - **`.mid` (Standard MIDI File)**: Öppna `.mid`-filer direkt i både **Rack** (`FILE` → Öppna / `IMPORT MIDI`) och i **Tracker/Modules** (`Öppna .xrns/.mid/.xm/...`) samt exportera flerkanals `.mid`-filer via **Export MIDI**.

---

## Kontroller & Tips

| Kontroll | Åtgärd |
| :--- | :--- |
| **Vrid ratt / regel** | Dra uppåt eller nedåt med vänster musknapp |
| **Finjustera ratt** | Håll inne `Shift` medan du drar |
| **Återställ enskild ratt** | Dubbelklicka på ratten/regeln |
| **TB-303 Not** | Vänsterklick = `+1` halvton, Högerklick = `-1` halvton |
| **Song-tidslinje** | Vänsterklick på takt = byt pattern, Högerklick = ta bort takt |

---

## Projektstruktur

```text
reborn/
├── Cargo.toml           # Beroenden (eframe, cpal, midir, rfd, serde, xmrs, xmrsplayer, zip, roxmltree, claxon)
├── src/
│   ├── main.rs          # Startpunkt och fönsterkonfiguration
│   ├── audio.rs         # Ljudmotor (cpal WASAPI), mixer, MIDI & realtidsclocka
│   ├── sequencer.rs     # Patterns, Song Mode, automation & ControlSnapshot
│   ├── tracker.rs       # Tracker-modulspelare (.xrns/.xm/.mod/.s3m/.it/.sid/.dw)
│   ├── xrns.rs          # Renoise .xrns ZIP/XML/FLAC/WAV-import, uppspelning & export
│   ├── vst_host.rs      # 64-bit VST2 plugin-host (.dll), ljud/MIDI & Win32 GUI-fönster
│   ├── rbs.rs           # Spara/öppna .reborn samt import av gamla .rbs-filer
│   ├── flp.rs           # FL Studio / Fruity Loops .flp binärimport (FLhd/FLdt)
│   ├── wav_export.rs    # Offline-rendering till 16-bitars 44,1 kHz stereo WAV
│   ├── midi.rs          # MIDI-ingång för live-spelning, tracker-inmatning & CC (midir)
│   ├── midi_file.rs     # Standard MIDI File (.mid) flerkanals-import & export
│   ├── gui.rs           # ReBirth RB-338 rack-gränssnitt (egui)
│   ├── knob.rs          # Anpassade hårdvarukomponenter (rattar, reglar, LED)
│   └── dsp/
│       ├── mod.rs       # Hjälpfunktioner, brusgenerator & 1-polsfilter
│       ├── sampler.rs   # Egen WAV/FLAC-sampler per tracker-kanal (kromatisk & one-shot)
│       ├── tb303.rs     # Syntmodeller (TB-303, SH-101, Minimoog, Juno-106, FM-DX)
│       ├── drums.rs     # Trummaskiner (TR-808, TR-909, TR-606, TR-707, CR-78)
│       └── effects.rs   # Distortion, Delay, PCF, Compressor, Reverb & Mod FX
```

---

## Bygga och köra

### Förutsättningar (Windows)
1. **Rust** (`rustup` / `cargo`):
   ```powershell
   winget install Rustlang.Rustup
   ```
2. **Visual Studio Build Tools** (med C++-länkaren `link.exe`):
   ```powershell
   winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
   ```

### Kompilera och starta
För bästa realtidsprestanda på ljudet, kör i `--release`-läge:
```powershell
cargo run --release
```

Den färdiga `.exe`-filen hamnar i `target\release\reborn.exe`.
