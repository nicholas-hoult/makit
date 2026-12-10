<h1 align="center">makit</h1>

<p align="center"><b>Ein leistungsstarkes Terminal für KI-Sessions.</b></p>

<h2 align="center">Claude Code, Codex und opencode in einem Terminal.</h2>

<p align="center">
  makit ist ein Terminal, gebaut für KI-Coding-Sessions. Es ist nativ und leichtgewichtig.<br>
  Führe Sessions nebeneinander in Splits und Tabs aus; jede frühere Session steht in der Seitenleiste,<br>
  einen Klick von der Stelle entfernt, an der du aufgehört hast – und die, die auf dich warten, sind markiert.
</p>

[简体中文](README.zh-CN.md) | [English](README.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | [Español](README.es.md) | [Français](README.fr.md) | [Português](README.pt-BR.md) | Deutsch | [Website](https://makit.unitysight.com/en/)

> Hinweis: Diese Übersetzung wurde maschinell erstellt und noch nicht von Muttersprachlern geprüft. Korrekturen sind über [Issues oder PRs](https://github.com/nicholas-hoult/makit/issues) jederzeit willkommen.

<p align="center">
  <a href="#license"><img alt="License: MIT OR Apache-2.0" src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg"></a>
  <img alt="Platform: macOS and Windows preview" src="https://img.shields.io/badge/platform-macOS%20%26%20Windows%20preview-lightgrey.svg">
  <img alt="Built with Rust" src="https://img.shields.io/badge/built%20with-Rust-orange.svg">
  <img alt="Status: 0.1" src="https://img.shields.io/badge/version-0.1-green.svg">
</p>

<p align="center">
  <a href="#install">Installation</a> ·
  <a href="#quick-start">Schnellstart</a> ·
  <a href="#keyboard-shortcuts">Tastenkürzel</a> ·
  <a href="#what-it-touches-on-your-machine">Datenschutz</a> ·
  <a href="#build-from-source">Aus dem Quellcode bauen</a>
</p>

**Nativ und leicht (7,7-MB-Installer).** Mehrere schöne integrierte Themes, mit Unterstützung für den Import von iTerm2-Themes. Rust + GPUI, keine als App getarnte Webseite. Nur lokal, nichts wird hochgeladen. **macOS + Windows (Vorschau), Linux folgt in 0.3.** Unterstützt **Claude Code**, **Codex** und **opencode**.

⭐ **Wenn es dir nützt, freuen wir uns sehr über einen Star oder einen Fork.** Wenn sich etwas falsch anfühlt oder du dir ein Feature wünschst, öffne einfach ein [Issue](https://github.com/nicholas-hoult/makit/issues). PRs sind ebenfalls willkommen.

<p align="center">
  <img src="screenshots/dark.de.jpg" alt="makit: links eine nach Zeit gruppierte Session-Liste, rechts geteilte Terminals" width="900">
</p>

> **Drei Dinge vorab**
> - macOS ist der Haupt-Build (ein Universal-Paket für Intel + Apple Silicon). Windows ist eine Vorschau; Linux ist für 0.3 geplant.
> - **Signiert und notarisiert** (ab 0.2.7): Es öffnet sich per Doppelklick. Versionen vor 0.2.7 sind nicht signiert; siehe „Erster Start“ weiter unten.
> - Du musst Claude Code, Codex oder opencode bereits auf deinem Rechner installiert haben. makit ersetzt sie nicht; es verwaltet nur ihre Sessions.

---

## Warum makit

Eine KI-Coding-Session ist ein Gespräch, das in einem Terminalfenster lebt. Schließt du das Fenster, benennst den Ordner um oder startest den Mac neu, liegt das Gespräch zwar noch auf der Festplatte, aber nichts zeigt mehr darauf. Wenn mehrere Projekte parallel laufen, weißt du nicht, welches Fenster auf dich wartet, und die Session vom letzten Dienstag ist „irgendwo“.

makit ändert die Einheit: **Die Session ist das Objekt, nicht das Fenster.** Es liest die Session-Aufzeichnungen, die Claude Code, Codex und opencode ohnehin schreiben. So wird jede Session aufgelistet, egal in welchem Terminal sie gestartet wurde – mit Projekt, Status und Verlauf – und sie bleibt in der Liste, auch wenn das Fenster längst weg ist.

Unix hat das gleiche Problem für Prozesse schon vor langer Zeit mit der Jobsteuerung gelöst. Das hier ist dasselbe für KI-Sessions:

| Unix-Jobsteuerung | makit |
|---|---|
| `jobs`: die Jobs und ihren Status auflisten | Die Session-Liste: läuft / wartet auf dich / inaktiv / gestoppt / archiviert |
| `Stopped (tty input)`: hängt fest und wartet auf dich | **Wartet auf Freigabe / auf eine Antwort**, mit Benachrichtigung |
| `fg %n`: einen Job zurückholen | Fortsetzen mit einem Klick, im ursprünglichen Verzeichnis |
| Schließt du das Terminal, ist der Job weg | Die Session-Aufzeichnung liegt auf der Festplatte: Sie überlebt das Fenster, einen Neustart und einen umbenannten Ordner |

## Was makit kann

### Keine Session mehr verlieren
Durchsucht `~/.claude` und `~/.codex`, gruppiert Sessions nach Projekt oder Status und durchsucht sie alle gemeinsam. Sessions aus jedem Terminal tauchen auf, auch solche, die schon lange gestoppt sind. Nichts muss migriert werden, nichts wird hochgeladen.

### Wissen, wer wartet
Ein Statuspunkt an jeder Session und eine Desktop-Benachrichtigung, sobald eine Freigabe oder eine Antwort braucht (Claude Code; installiere den Hook in den Einstellungen). Öffne zehn Sessions und schau an einer Stelle nach statt in zehn Fenstern.

### Dort weitermachen, wo du aufgehört hast
Setze eine Session in ihrem ursprünglichen Arbeitsverzeichnis fort. Wurde dieses Verzeichnis gelöscht oder verschoben, stellt makit die Verknüpfung wieder her, damit eine Claude-Code-Session nicht „verloren“ ist.

### Nachlesen, mit neu umbrochenem Text *(experimentell, standardmäßig aus)*
Die Ausgabe von Agenten ist hart auf die Breite umbrochen, in der sie geschrieben wurde. Aktiviere in den Einstellungen die umfließende Ansicht, dann wird der Verlauf beim Ändern der Fenstergröße aus der Session-Datei neu gesetzt, während der Live-Teil ein echtes Terminal bleibt.

### Geteilte Terminals
Baumartige Splits, deren Größe du per Ziehen änderst, sodass du auf einem Bildschirm mehrere Sessions im Blick behältst.

## Außerdem

- **Leicht**: nativ in Rust + GPUI, keine eingepackte Webseite. 7,7-MB-Installer (eine Architektur), etwa 15 MB als Universal-Paket.
- **Schnell**: Die Session-Liste steht bei bis zu 5.000 Sessions nach etwa 0,6–0,9 s bereit; jeder neue Eintrag in einer sehr langen Unterhaltung kostet etwa 0,04 ms (Daten und Methode unter „Performance“ weiter unten).
- **Neun Sprachen**: Chinesisch, Englisch, Japanisch, Koreanisch, Spanisch, Französisch, Portugiesisch, Deutsch und Arabisch (vorerst von links nach rechts angeordnet). Die Oberfläche folgt standardmäßig der Systemsprache; in den Einstellungen kannst du umschalten. Außer Chinesisch und Englisch sind die Texte maschinell übersetzt und noch nicht von Muttersprachlern geprüft, daher sind Korrekturen willkommen.
- **Schön**: Mehrere schöne integrierte Themes, mit Unterstützung für den Import von iTerm2-Themes. Sie folgen der hellen / dunklen Systemeinstellung.
- **Plattformübergreifend**: macOS + Windows (Vorschau), Linux folgt in 0.3.

<p align="center"><img src="screenshots/demo-search.de.gif" alt="⌘K: alle Sessions durchsuchen und fortsetzen" width="720"><br><sub>⌘K: alle Sessions durchsuchen und fortsetzen</sub></p>

<p align="center"><img src="screenshots/demo-wait.gif" alt="Eine Session wechselt von „läuft“ zu „wartet auf Freigabe“" width="720"><br><sub>Eine Session wechselt von „läuft“ zu „wartet auf Freigabe“</sub></p>

<p align="center"><img src="screenshots/demo-switch.de.gif" alt="Wechsel zwischen Panes und Tabs" width="720"><br><sub>Wechsel zwischen Panes und Tabs</sub></p>

### Screenshots

<table>
  <tr>
    <td><img src="screenshots/light.jpg" alt="Helles Theme: GitHub Light"></td>
    <td><img src="screenshots/catppuccin.jpg" alt="Dunkles Theme: Catppuccin Mocha"></td>
    <td><img src="screenshots/dayfox.jpg" alt="Helles Theme: Dayfox"></td>
  </tr>
  <tr>
    <td align="center">GitHub Light</td>
    <td align="center">Catppuccin Mocha</td>
    <td align="center">Dayfox</td>
  </tr>
</table>

### Performance

Mit einer Seitenleiste voller **1.200 Sessions** (60 Projekte × 20 Sessions):

<p align="center">
  <img src="screenshots/stress-1200-sessions.de.jpg" alt="Seitenleiste mit 1.200 Sessions" width="640">
</p>

**Größe**

| Metrik | Gemessen |
|---|---|
| Installer (`.dmg`, eine Architektur) | 7,7 MB |
| Ausführbare Datei (eine Architektur) | 18,9 MB |
| Installer, Universal (Intel + Apple Silicon) | etwa 15 MB |

**Start und Speicher bei vielen Sessions**

„Session-Liste bereit“ ist die Zeit vom Prozessstart, bis die Session-Liste für die Seitenleiste verfügbar ist. „Kalt“ ist der erste Start (ohne Scan-Cache), „warm“ ist der Median (Min.–Max.) über die folgenden Starts. Der Speicher ist der resident belegte Speicher 8 s nach dem Start.

| Szenario | Sessions | Auf der Festplatte | Kalt | Warm | Speicher von makit |
|---|---|---|---|---|---|
| Kleine Sessions | 24 | 1 MB | 561 ms | 616 (562–745) ms | 55 MB |
| Kleine Sessions | 600 | 3 MB | 778 ms | 594 (560–742) ms | 57 MB |
| Kleine Sessions | 1.200 | 5 MB | 736 ms | 691 (587–753) ms | 59 MB |
| Kleine Sessions | 5.000 | 20 MB | 1.049 ms | 890 (770–1.450) ms | 73 MB |
| Sessions mit 2 MB | 200 | 401 MB | 1.644 ms | 703 (513–1.325) ms | 57 MB |
| Sessions mit 1 MB | 1.000 | 1.004 MB | 3.258 ms | 1.519 (864–4.634) ms | 67 MB |
| 8 Terminal-Panes, jeweils mit einer Shell | 24 | 1 MB | 595 ms | 724 (636–949) ms | 64 MB (80 MB mit den 8 Shells) |

**Eine sehr lange Unterhaltung** (geöffnet in der Unterhaltungsansicht: erst das vollständige Einlesen, dann die Kosten pro neu angehängtem Eintrag, 3 Durchläufe):

| Session-Datei | Einträge der Unterhaltung | Erstes vollständiges Einlesen | Jeder weitere neue Eintrag |
|---|---|---|---|
| 5 MB | 2.774 | 24–30 ms | 0,05–0,06 ms |
| 50 MB | 27.733 | 230–236 ms | 0,04–0,05 ms |
| 200 MB | 110.931 | 0,93–0,97 s | 0,04 ms |

**Testbedingungen**: Intel Core i7-1068NG7 (2,3 GHz, 4 Kerne), macOS 26.6.2, Release-Build, eine Architektur. Der Rechner war nicht völlig im Leerlauf (eine IDE und andere Tools liefen), daher die Bereiche.

**Hinweise**:
- Das erste Einlesen einer langen Unterhaltung wächst linear mit ihrer Größe. Jedes *spätere* Update braucht im Normalfall konstante Zeit (neue Einträge werden am Ende der Unterhaltung angehängt). Ein Rewind oder eine Antwort, bei der sich parallele Tool-Call-Blöcke verzweigen, baut die Ansicht einmal neu auf, was bei 50 MB etwa 23 ms dauert. Vor #269 ging jedes Update die gesamte Unterhaltung erneut durch (etwa 1,4 ms bei 5 MB, etwa 110 ms bei 200 MB). Die Zahlen zum ersten Einlesen wurden auf demselben Rechner zu einem anderen Zeitpunkt neu gemessen, sind also nicht eins zu eins mit dem vorherigen Durchlauf vergleichbar.
- Die Session-Dateien sind synthetisch (abwechselnde User-/Assistant-Einträge von etwa 1,7 KB, verkettet wie in einer echten Session), keine echten Unterhaltungen.
- „Warm“ nutzt den Scan-Cache, den makit beim vorherigen Lauf geschrieben hat. Wurde ein Lauf beendet, bevor der Cache geschrieben war, verhält sich der nächste Start wie ein kalter – deshalb kann der Bereich bei „warm“ groß sein.
- Diese Zahlen stammen von einem Intel-Rechner. Apple Silicon wurde nicht getestet und schneidet womöglich besser ab.
- Noch nicht gemessen: Scroll- und Suchlatenz bei einer riesigen Liste, Durchsatz bei sehr großen Terminalausgaben.
- Zum Reproduzieren: `bash native/scripts/bench.sh` (nutzt die mit `bundle.sh` gepackte App; für eine einzelne lange Datei `python3 native/scripts/fake-sessions.py /tmp/mk 1 1 en 51200`, das erzeugt eine 50-MB-Session).

---

## Name und Geschichte

**makit** hat zwei Bedeutungen: *make it* (etwas wahr machen) und *make + kit* (ein Werkzeugkasten, um Dinge zu erledigen). Der Slogan lautet **Make It Happen**.

Der Ursprung ist ganz konkret: Es ist Mittwochnachmittag und du arbeitest am Login-Feature. Auf dem Bildschirm hast du einen Editor, ein Terminal und zwei oder drei KI-Coding-Sessions: eine wartet auf deine Freigabe, eine ist gerade fertig geworden, eine liegt seit gestern brach. Am nächsten Tag weißt du nicht mehr, wo die Diskussion von gestern stehen geblieben ist, und musst Dutzende Unterhaltungen nach der über „Login“ durchwühlen; oder die Terminalfenster sind überall verstreut, und du erkennst nur durch einzelnes Öffnen, welches noch lebt und welches auf dich wartet.

KI-Tools sind um **Sessions** herum organisiert, Entwickler denken dagegen in **Aufgaben**: „Ist das Login-Feature fertig?“, nicht „Wo ist Session Nummer 5?“. makit beginnt mit dem grundlegendsten Schritt: die verstreuten Sessions in einer Oberfläche zusammenführen, ihren Status sichtbar machen und dich mit einem Klick zu jeder davon zurückbringen.

---

<a id="install"></a>
## Installation

### Download

Für macOS gibt es ein Universal-Paket; Intel und Apple Silicon verwenden dieselbe Datei. Jedem Release liegt außerdem eine Windows-Vorschau als Zip bei.

**[→ Die neueste Version von Releases herunterladen](https://github.com/nicholas-hoult/makit/releases/latest)** (`makit-<version>-universal.dmg`, etwa 15 MB; `-arm64` und `-x64` sind etwa halb so groß, falls du den Chip deines Macs kennst)

Lade die `.dmg` herunter, öffne sie und ziehe makit in den Ordner „Programme“.

### Homebrew

```bash
brew install --cask nicholas-hoult/tap/makit
```

Homebrew installiert dieselbe signierte, notarisierte App.

<a id="first-launch-unsigned-this-step-is-required"></a>
### Erster Start

Ab 0.2.7 ist die App mit einer Apple Developer ID signiert und von Apple notarisiert: Doppelklick auf `makit.app`, und sie öffnet sich. Nichts muss freigegeben werden.

**Frühere Versionen (vor 0.2.7) sind nicht signiert.** macOS blockiert sie beim ersten Start; wähle eine der beiden Möglichkeiten:

**Möglichkeit 1: In den Systemeinstellungen erlauben**

1. Doppelklicke auf `makit.app`. Du siehst den Hinweis „kann nicht geöffnet werden“; klicke auf „Fertig“
2. Öffne **Systemeinstellungen → Datenschutz & Sicherheit** und scrolle nach unten; dort steht „makit wurde blockiert“
3. Klicke auf **Trotzdem öffnen** und bestätige noch einmal

**Möglichkeit 2: Das Quarantäne-Flag über die Kommandozeile entfernen**

Wenn die Meldung „**ist beschädigt und kann nicht geöffnet werden**“ lautet (häufig bei Paketen, die über einen Browser geladen wurden), führe Folgendes aus:

```bash
xattr -dr com.apple.quarantine /Applications/makit.app
```

Danach öffnest du die App wie gewohnt per Doppelklick.

> Diese Schritte gelten nur für die nicht signierten Versionen. Wenn du dich damit nicht wohlfühlst: Der gesamte Quellcode liegt hier, und du kannst ihn selbst bauen (siehe Ende dieser Seite).

### Voraussetzungen

makit verwaltet KI-CLIs, **die du bereits installiert hast**, du brauchst also mindestens eine davon:

- [Claude Code](https://claude.ai/code)
- [Codex](https://github.com/openai/codex)
- [opencode](https://opencode.ai)

Ist keine davon installiert, ist makit beim Öffnen leer.

---

<a id="quick-start"></a>
## Schnellstart

1. Öffne makit; die gefundenen Sessions werden links aufgelistet
2. Mit `⌘K` suchst du nach einem Projekt oder einer Aufgabe, mit Enter setzt du fort
3. `⌘T` öffnet einen neuen Terminal-Tab; du kannst darin auch einfach `claude` oder `codex` eintippen
4. `⌘D` teilt links/rechts, sodass du zwei Sessions auf einem Bildschirm siehst

---

<a id="keyboard-shortcuts"></a>
## Tastenkürzel

Die gebräuchlichsten:

| Taste | Aktion |
|---|---|
| `⌘K` | Befehlspalette: Projekte / Aufgaben suchen, mit Enter eine Session fortsetzen |
| `⌘T` | Neuer Terminal-Tab |
| `⌘D` / `⌘⇧D` | Teilen links/rechts / oben/unten |
| `⌘L` | Die Session des aktuellen Tabs in der Seitenleiste finden |
| `⌘,` | Einstellungen |

<details>
<summary>Alle Tastenkürzel</summary>

**Sessions**

| Taste | Aktion |
|---|---|
| `⌘K` | Befehlspalette: Projekte / Aufgaben suchen, mit Enter eine Session fortsetzen |
| `⌘⇧F` | Suchfeld der Seitenleiste fokussieren |
| `⌘L` | Die Session des aktuellen Tabs in der Seitenleiste finden |
| `⌘B` | Seitenleiste ein- / ausklappen |
| `⌘I` | Mitteilungszentrale |
| `⌘R` | Session-Liste neu einlesen |
| `⌘,` | Einstellungen |

**Tabs**

| Taste | Aktion |
|---|---|
| `⌘T` | Neuer Terminal-Tab |
| `⌘W` | Aktuellen Tab schließen (samt der darin laufenden Prozesse) |
| `⌘1` ~ `⌘9` | Zum N-ten Tab im aktuellen Split wechseln |
| `⌘[` `⌘]`, `⌘←` `⌘→` | Vorheriger / nächster Tab (mit Umbruch am Ende) |
| `⌃Tab`, `⌃⇧Tab` | Wie oben |

**Splits**

| Taste | Aktion |
|---|---|
| `⌘D` | Teilen links/rechts |
| `⌘⇧D` | Teilen oben/unten |
| `⌥⌘1` ~ `⌥⌘9` | Zum N-ten Split wechseln |
| `⌥⌘` + Pfeiltasten | Zum benachbarten Split wechseln |
| `⌥⌘↩` | Den aktuellen Split maximieren / wiederherstellen |

**Im Terminal**

| Taste | Aktion |
|---|---|
| `⌘F` | Im aktuellen Terminal suchen |
| `⌘=` `⌘-` `⌘0` | Schriftgröße vergrößern / verkleinern / zurücksetzen |
| `⌘` + Klick auf einen Pfad | Diese Datei oder dieses Verzeichnis öffnen (relative Pfade werden relativ zum aktuellen Verzeichnis aufgelöst) |

> **Kombinationen mit `⌃` werden nie abgefangen**: `⌃C`, `⌃R`, `⌃L`, `⌃D` usw. gehen unverändert an das Programm im Terminal; makit fängt sie nicht ab. Die einzige Ausnahme ist `⌃Tab` zum Wechseln der Tabs.

Die vollständige Liste findest du im Einstellungsbereich der App.

</details>

---

## Welche KI-CLIs werden unterstützt

Drei, aber **ihre Fähigkeiten unterscheiden sich**, lies das also bitte vor der Installation:

| | Claude Code | Codex | opencode |
|---|---|---|---|
| Vorhandene Sessions auf diesem Rechner einlesen | ✅ | ✅ | ✅ |
| Frühere Sessions fortsetzen | ✅ | ✅ | ✅ |
| Neue Sessions starten | ✅ | ✅ | ✅ |
| Status „läuft“ | ✅ | ✅ (solange ein codex-Prozess die Session geöffnet hat) | ✅ |
| Status „beschäftigt“ | ✅ | ❌ wird als inaktiv angezeigt | ✅ |
| Status „wartet auf dich“ | ✅ | ❌ | ❌ |
| Desktop-Benachrichtigungen | ✅ | ❌ | ❌ |
| Detailkarte beim Überfahren (Verzeichnis, Branch, erstes / letztes Thema) | ✅ | ✅ | nicht geprüft |
| Fortsetzen, nachdem das Startverzeichnis gelöscht wurde | ✅ | entfällt (Codex indiziert Sessions nicht nach Verzeichnis) | nicht geprüft |

**Warum die Unterschiede**: Claude Code schreibt seinen Live-Status nach `~/.claude/sessions/<pid>.json`, was makit liest. Codex hat nichts Vergleichbares, daher sieht makit nur, ob ein codex-Prozess die Session geöffnet hat: läuft oder inaktiv, nie beschäftigt oder wartend. opencode hält seine Sessions in einer SQLite-Datenbank, die makit schreibgeschützt (über die System-SQLite-Bibliothek) liest, um „läuft“ und „beschäftigt“ anzuzeigen.

Die Pfade für Codex und opencode wurden weniger auf echten Rechnern getestet als der für Claude Code; betrachte ihre Statusanzeige als Best-Effort.

Andere CLIs (Gemini usw.) werden vorerst nicht unterstützt.

---

<a id="what-it-touches-on-your-machine"></a>
## Was makit auf deinem Rechner anfasst

Eine App, die `~/.claude` liest – du hast das Recht, genau zu wissen, was sie tut. Hier ist alles:

**Liest**

- `~/.claude/projects/`, `~/.claude/sessions/`, `~/.codex/sessions/` und die SQLite-Datenbank von opencode (schreibgeschützt) — liest vorhandene Sessions ein, um Liste und Status aufzubauen

**Schreibt**

- `~/.claude/makit/` — makits eigene Daten: Einstellungen, Archiveinträge, Icon-Cache, Logs (`logs/`, nur die letzten 7 Tage bleiben erhalten, ohne Inhalte von Unterhaltungen) und der Socket für die Hook-Kommunikation. Wenn du das Verzeichnis löschst, bleiben deine Sessions unberührt
- `~/.claude/projects/` — **nur wenn du bei einer Claude-Code-Session, deren Startverzeichnis gelöscht / umbenannt wurde, auf Fortsetzen klickst**, legt makit hier einen symbolischen Link an, damit Claude Code die Unterhaltung an ihrem ursprünglichen Ort findet; sonst schreibt es hier nichts
- `~/.claude/settings.json` — **wird nur geschrieben, wenn du auf die Schaltfläche „Hook installieren“ klickst**. Installierst du den Hook nicht, ändert makit daran kein einziges Zeichen

**Lokale Session-Verbindung (standardmäßig aus)**

- Erst nachdem du in den Einstellungen „Andere Programme auf diesem Mac meine Sessions lesen lassen“ aktiviert hast: makit lauscht auf `~/.makit/link.sock` (das Verzeichnis hat 0700, der Socket 0600, sodass sich nur dein eigener Benutzer verbinden kann). Andere Programme auf diesem Rechner können dann deine Sessions auflisten und deren Unterhaltungen **schreibgeschützt** lesen; darüber lässt sich nichts in eine Session eintippen. Schaltest du die Einstellung aus, wird der Socket sofort geschlossen und die Datei entfernt.
- Eine zweite, separate Einstellung „Ihnen auch erlauben, Sessions zu beantworten und freizugeben“ (standardmäßig aus, setzt die erste voraus) erlaubt diesen Programmen, eine Antwort in eine Session einzutippen, die auf dich wartet, oder eine Berechtigungsabfrage zu genehmigen / abzulehnen. Sie schreibt nur in Sessions, die in einem makit-Tab geöffnet sind, und nur, solange die Session an einem Prompt steht, nie während sie arbeitet.

**Netzwerk**

- Nur eine einzige Anfrage: Wenn ein Tool-Icon zum ersten Mal angezeigt wird, lädt makit das Favicon von `anthropic.com` / `openai.com` herunter, speichert es lokal und fragt es nie wieder an
- Nichts wird hochgeladen, es gibt keine Telemetrie und kein Konto

**Prozesse**

- Bei Terminals, die du in makit öffnest, **beendet das Schließen des Tabs alles darin** — auch Hintergrundprozesse, die du in diesem Tab von Hand gestartet hast (zum Beispiel einen Dev-Server). Das ist Absicht: Ein Tab ist eine Session, und sie soll nach dem Schließen nicht im Hintergrund weiter Speicher und Tokens verbrauchen. Starte Prozesse, die weiterlaufen sollen, außerhalb von makit.

---

## FAQ

### Worin unterscheidet sich das von einem Terminal oder einem Multiplexer?
makit enthält zwar geteilte Terminals, ist aber um Sessions statt um Fenster herum organisiert: Es listet Sessions auf, die irgendwo gestartet wurden, bewahrt ihren Verlauf und sagt dir, welche gerade wartet. Nutze es neben dem Terminal, das du magst.

### Welche Agenten werden unterstützt?
Claude Code, Codex und opencode. Sessions aller drei lassen sich auflisten und fortsetzen. Der Status „wartet auf dich“ und die Benachrichtigungen gibt es vorerst nur für Claude Code.

### Lädt es meine Sessions hoch?
Nein. Es liest lokale Dateien. Die Update-Prüfung fragt nur Versionsinformationen ab; nichts über deine Sessions, Pfade oder Projekte wird gesendet.

### Ist es signiert?
Ja, ab 0.2.7: signiert mit einer Apple Developer ID und von Apple notarisiert. Das Zertifikat trägt den bürgerlichen Namen des Autors, weil es sich um ein Konto für Einzelentwickler handelt. Versionen vor 0.2.7 sind nicht signiert; die Schritte zum Öffnen stehen unter „Erster Start“.

---

## Bekannte Probleme

Derzeit gibt es keine bestätigten blockierenden Probleme. Wenn du auf ein Problem stößt, öffne bitte ein Issue und gib die makit-Version (Einstellungen → Über), deine macOS-Version und den Inhalt von „Diagnose kopieren“ an.

---

## Roadmap

- [x] Session-Scan, Fortsetzen, Statusanzeige
- [x] Geteilte Terminals, Tabs per Drag & Drop verschieben
- [x] Befehlspalette und Suche
- [x] Das Schließen eines Tabs räumt den Session-Prozess vollständig auf
- [ ] Onboarding beim ersten Start
- [ ] Benachrichtigungen über Updates
- [x] Windows-Vorschau (Zip liegt jedem Release bei)
- [ ] Linux (0.3)

---

<a id="build-from-source"></a>
## Aus dem Quellcode bauen

```bash
git clone https://github.com/nicholas-hoult/makit.git
cd makit

# Development mode (use --fast for everyday work: dependencies are optimized, your own code stays debug; the first build takes a few minutes to twenty-some minutes)
bash native/scripts/dev.sh --fast

# Package the .app (release build, signed locally)
bash native/scripts/bundle.sh
# Output is at .worktrees/.target-gpui/release/bundle/makit.app (when run in the main directory); without .worktrees it is at native/target/release/bundle/
```

Voraussetzungen: macOS, Rust stable.

Tests ausführen:

```bash
cargo test --manifest-path native/Cargo.toml   # main app
cargo test --manifest-path core/Cargo.toml     # session scanning, resume, and other core logic
```

---

## Tech-Stack

Reines Rust: Die Oberfläche basiert auf [GPUI](https://www.gpui.rs/) (dem UI-Framework von Zed), der Terminal-Kern auf [alacritty_terminal](https://github.com/alacritty/alacritty). Das Build-Ergebnis ist eine eigenständige `.app`; nach der Installation werden weder Node noch Rust benötigt.

---

## Mitwirken

- ⭐ Wenn es dir nützt, gib ihm einen **Star**; wenn du etwas ändern willst, mach einen **Fork** und probier nach Herzenslust herum
- Wenn du auf ein Problem stößt oder ein neues Feature möchtest, öffne ein [Issue](https://github.com/nicholas-hoult/makit/issues) (die Vorlage erinnert dich daran, Version und Diagnose anzuhängen)
- Wenn du möchtest, dass deine Änderungen übernommen werden, öffne einfach einen PR; bei größeren Änderungen eröffne bitte zuerst ein Issue zur Diskussion

---

<a id="license"></a>
## Lizenz

Doppelt lizenziert, nach deiner Wahl:

- [MIT](LICENSE-MIT)
- [Apache License 2.0](LICENSE-APACHE)

Sofern du nichts anderes ausdrücklich erklärst, wird jeder Beitrag, den du zu diesem Projekt einreichst, unter der oben genannten Doppellizenz veröffentlicht, ohne zusätzliche Bedingungen.

Lizenzen von Drittanbietern: [Rust-Abhängigkeiten](THIRD_PARTY_LICENSES.md), [integrierte Farbthemes](THIRD_PARTY_THEMES.md).

## Danksagung

- [GPUI](https://www.gpui.rs/), [alacritty_terminal](https://github.com/alacritty/alacritty) — das Fundament dieser App
- [Claude Code](https://claude.ai/code) — die Arbeitsweise, die es mitgebracht hat, kam zuerst, und erst danach der Bedarf, diese Arbeitsweise zu verwalten
