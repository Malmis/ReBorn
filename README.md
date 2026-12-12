# ReBorn RB-338

En native desktop-synthesizer och trummaskin i **Rust**, inspirerad av den klassiska **Propellerhead ReBirth RB-338**. Byggd med `cpal` (WASAPI) för låg latens i realtid och `eframe`/`egui` för ett klassiskt hårdvarurack-gränssnitt.

---

## Funktioner

### 4 klassiska hårdvarumoduler
- **2× TB-303 (Acid Bassline)**
  - Sawtooth- och Square-oscillator (`SAW` / `SQR`)
  - 4-pols resonant lågpassfilter med **Tune**, **Cutoff**, **Reso**, **Env.Mod**, **Decay** och **Accent**
  - 16-stegssequencer med **Gate**, **Not** (vänsterklick `+1` halvton, högerklick `-1` halvton), **Oktav** (`-`, `0`, `+`), **Accent** (`A`) och **Slide** (`S`)
- **TR-808 Rhythm Composer**
  - Helt realtidssyntetiserad 808 (BD, SD, LT, MT, HT, CP, CH, OH + Accent)
  - 8 röda level-rattar och klassiska 4-färgade stegknappar med röda LED-lampor
- **TR-909 Rhythm Composer**
  - Helt realtidssyntetiserad 909 (BD, SD, LT, MT, HT, CP, CH, OH + Accent)
  - 8 level-rattar och klassiska grå 909-stegknappar med röda LED-lampor

### Mixer & Effektrack
- **MIX-strip per maskin**: Vertikal volymregel (`VOL`), **Mute (`M`)**, **Solo (`S`)** samt effekt-sends (**DIST**, **PCF**, **DELAY**).
- **MASTER**: Vertikal master-regel med dubbla 12-segments LED-VU-mätare.
- **PCF (Pattern Controlled Filter)**: Valbart Bandpass (`BP`) eller Lowpass (`LP`) med vertikala **FREQ**- och **Q**-reglar.
- **DELAY**: Tempo/ms-delay med röd LED-display, **TIME**, **F.BACK** och **LEVEL**.
- **DIST**: Overdrive/waveshaper med **AMOUNT** och **SHAPE**.
- **COMP (Master Compressor)**: På/av-knapp med röd LED, **RATIO**, **THRES** samt realtids **GR** (Gain Reduction)-mätare.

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

### Filstöd, WAV-export & MIDI
- **`.reborn` / `.json`**: Sparar och öppnar hela projektet förlustfritt (alla 8 patterns, reglagelägen, inspelad låt och automation).
- **`.rbs` (Propellerhead ReBirth)**: Importstöd för både **ReBirth 2.x** (`CAT ` / `RB40` IFF-format) och **ReBirth 1.x** (`MThd` MIDI/SysEx).
- **Export WAV**: Offline-renderar din inspelade låt (inklusive all automation) eller 4 takter av ditt nuvarande pattern direkt till en 16-bitars 44,1 kHz stereo `.wav`-fil.
- **MIDI-stöd (`MIDI`-menyn)**: Anslut MIDI-keyboard eller MIDI-controller:
  - **Kanal 1**: Spela **TB-303 #1** live
  - **Kanal 2**: Spela **TB-303 #2** live
  - **Kanal 10**: Trigga **TR-808 / TR-909** (GM-trummappning)
  - **MIDI CC**: `CC 74` (Cutoff), `CC 71` (Reso), `CC 1` (EnvMod), `CC 75` (Decay), `CC 7` (Master Vol), `CC 91` (Delay Level), `CC 93` (Distortion Amount)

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
├── Cargo.toml           # Beroenden (eframe, cpal, rfd, serde, serde_json)
├── src/
│   ├── main.rs          # Startpunkt och fönsterkonfiguration
│   ├── audio.rs         # Ljudmotor (cpal WASAPI), mixer & realtidsclocka
│   ├── sequencer.rs     # Patterns, Song Mode, automation & ControlSnapshot
│   ├── rbs.rs           # Spara/öppna .reborn samt import av gamla .rbs-filer
│   ├── gui.rs           # ReBirth RB-338 rack-gränssnitt (egui)
│   ├── knob.rs          # Anpassade hårdvarukomponenter (rattar, reglar, LED)
│   └── dsp/
│       ├── mod.rs       # Hjälpfunktioner, brusgenerator & 1-polsfilter
│       ├── tb303.rs     # TB-303 synt & 4-pols resonant filter
│       ├── drums.rs     # Syntetiserade TR-808 & TR-909 trummaskiner
│       └── effects.rs   # Distortion, Delay & PCF-filter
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
