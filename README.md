# AKS — Adaptive Knowledge System · 0.2.0

Rust-Workspace für eine eigenständige, adaptive Wissensdatenbank. Gedacht als Standalone-Service sowie als Wissensinfrastruktur für Personal OS und ARCS. V0.2 erweitert den vorherigen V0.1-Workspace. AKS aktualisiert vorhandene SQLite-Datenbanken beim Öffnen. Vor dem ersten Start mit einer vorhandenen Datenbank ein Backup anlegen. Alte projizierte Relationen ohne Freigabemarker bleiben ausgeblendet.

## Start (Linux / Windows / macOS)

Voraussetzungen: aktuelles stabiles Rust inkl. Cargo, C-Compiler für SQLite (Linux z. B. `build-essential`, Windows MSVC Build Tools). Die erste Cargo-Ausführung lädt die Abhängigkeiten aus crates.io.

```bash
# Linux / Bash
export AKS_OWNER_TOKEN=$(openssl rand -hex 32)
printf '%s\n' "$AKS_OWNER_TOKEN"  # nur im eigenen lokalen Terminal anzeigen
cargo run --locked -p aks-server
```

```powershell
# Windows PowerShell
$env:AKS_OWNER_TOKEN = ([guid]::NewGuid().ToString('N') + [guid]::NewGuid().ToString('N'))
$env:AKS_OWNER_TOKEN
cargo run --locked -p aks-server
```

AKS Studio öffnet sich unter `http://127.0.0.1:8080`. Nach dem Verbinden kannst du Objekte suchen, anlegen und bearbeiten. Der Owner verwaltet außerdem Freigaben, Archiv und Revisionen. Die Basisversion läuft lokal.

```bash
bash scripts/check.sh
```

Die Abhängigkeitsversionen stehen in `Cargo.lock`. Der Prüfstatus steht in [VALIDATION.md](docs/VALIDATION.md).

## Konfiguration

| Variable | Standard / Zweck |
|---|---|
| `AKS_OWNER_TOKEN` | Pflicht; zufälliger, eindeutiger Token (32–256 Zeichen) |
| `AKS_LOCAL_TOKEN` | Optional; lokale KI: Originale lesen, erstellen und bearbeiten |
| `AKS_CLOUD_TOKEN` | Optional; nur freigegebene Projektionen lesen, bewegen und verknüpfen |
| `AKS_READER_TOKEN` | Optional; nur freigegebene Projektionen lesen |
| `AKS_ACCESS_POLICY` | Optionaler Pfad zu einer JSON-Datei mit Berechtigungsregeln pro Token. [Format und Beispiel](docs/SECURITY.md#konfigurierbare-berechtigungen) |
| `AKS_NAMESPACE` | `default`; Serverinstanz-Namespace |
| `AKS_DB` | `aks.sqlite3` |
| `AKS_BIND` | `127.0.0.1:8080` |
| `AKS_ALLOW_REMOTE` | Standard aus; bei `1` auch Nicht-Loopback-Bindung erlaubt. TLS-Proxy und Zugriffsschutz erforderlich. |
| `AKS_OLLAMA_MODEL` | Optional; tatsächlich lokal laufendes Embedding-Modell |
| `AKS_OLLAMA_MODEL_VERSION` | Pflicht bei Ollama; unveränderlicher Versionsbezeichner / Modell-Digest |
| `AKS_OLLAMA_DIMENSIONS` | Pflicht bei Ollama; tatsächliche Ausgabegröße des Modells |

Die Tokens werden nicht in der Datenbank oder im Browser-Storage gespeichert. Sie gelten für die gesamte Sitzung bzw. Instanz. Keine echte Multiuser-Authentifizierung, kein Token-Expiry. Nicht direkt öffentlich ins Internet stellen.

## AKS Studio

- Bibliothek mit Seiten, hybrider Suche und verlinkten Objekten.
- Editor für Inhalte, Typen, Metadaten, Quellen, Sensibilität und Gültigkeit. Ein Revisionskonflikt bleibt sichtbar und der Entwurf bleibt im Editor.
- Navigation im Beziehungsgraphen, Freigaben, semantische Korrektur mit Simulation, Revisionen ansehen und als neuen Stand wiederherstellen.
- Textdateien mit Vorschau importieren. Ein exportiertes Original lässt sich als neues Objekt importieren. Die gewählte Sensibilität wird beim Import angewendet. Der Import prüft das referenzierte Schema und hat ein Limit von 256 KiB pro Datei.

## Backup und Wiederherstellung

```bash
cargo run --locked -p aks-server -- backup ./aks-backup.sqlite3
cargo run --locked -p aks-server -- verify-backup ./aks-backup.sqlite3
cargo run --locked -p aks-server -- restore ./aks-backup.sqlite3 ./aks-restored.sqlite3
AKS_DB=./aks-restored.sqlite3 cargo run --locked -p aks-server
```

`backup` kopiert die durch `AKS_DB` ausgewählte Datenbank. Die Online-Sicherung schließt bereits bestätigte WAL-Änderungen ein. `restore` prüft die Sicherung und legt das Ergebnis unter einem neuen Dateinamen ab. Der Zielpfad muss frei sein. Die SQLite-Datei enthält Originale, Revisionen, Freigaben und Ereignisse aller Namespaces dieser Datenbank. Tokens, die Policy-Datei und die Einstellungen für Embedding-Provider stammen weiterhin aus der Startkonfiguration.

## Implementierter Kern

- Wissensobjekte mit UUID, Typ, Schemaversion, Inhalt, Metadaten, Quellen, zeitlicher Gültigkeit und Sensibilitätslabel.
- Registrierbare Objektschemata mit Pflicht-Metadatenfeldern.
- SQLite-Persistenz, atomare Revisionen/Audit-Ereignisse, optimistische Nebenläufigkeitskontrolle, Namespaces.
- Volltext auf Tokenbasis, hybride Suche, lokale Vektor-Baseline, optionaler lokaler Ollama-Adapter.
- Versionierte semantische Räume und Reindexierung einzelner Objekte, unveränderlicher Basisvektor pro Inhalt/Embedding-Version, adaptive Vektoren.
- Annäherung/Entfernung an Referenzobjekt, Simulation, Driftgrenze, Wiederherstellung per neuer Revision.
- Getrennte Original- und Projektionsrepräsentationen; manuell geprüfte Cloud-Freigaben; Freigabeentzug bei Inhaltsänderung.
- Gerichtete typisierte Beziehungen, Erstellung und Entfernung; rohe und projizierte Relationen getrennt.
- Archivierung und Wiederherstellung; kein physisches Löschen in dieser Version.
- Versionierte REST-API und lokale Weboberfläche AKS Studio.
- Traits für Storage, Embeddings, Policies, Projektionen, Suche, adaptive Strategien, Verifikation, Extraktion, Indexe und Events.
- Integrationstests, CI-Workflow, Dockerfile, HTTP-Beispiele.

Die Native Data API unter `/v1/native` dient dem Zugriff auf Originaldaten. Die Abstract Artifact API unter `/v1/artifacts` verwendet freigegebene Projektionen mit eigenen IDs und Revisionen. Die Weboberfläche wählt anhand der Rolle. MCP greift über die Artifact API zu. [REST-API und Rollen](docs/API.md)

## Echte Embeddings statt Hash-Baseline

Die Default-Vektoren basieren auf deterministischem Feature-Hashing von Wörtern/Bigrams. Sie sind **keine neuronalen semantischen Embeddings**. Das System startet so ohne Modell-Download. Der Ollama-Adapter ruft ausschließlich `http://127.0.0.1:11434/api/embed` auf. Voraussetzung: ein lokales Embedding-Modell, keine Weiterleitung an einen Cloud-Dienst, überprüfte Dimensionen und ein stabiler Modell-Digest. Der Adapter ist nicht live getestet.

Beispiel (Dimensionen und Versionskennung entsprechend dem tatsächlich installierten Modell setzen):

```bash
export AKS_OLLAMA_MODEL=nomic-embed-text
export AKS_OLLAMA_MODEL_VERSION='<lokaler-modell-digest>'
export AKS_OLLAMA_DIMENSIONS=768
cargo run -p aks-server
```

Als Owner `POST /v1/native/spaces/ollama-local-v1` aufrufen. Neue Objekte werden in allen registrierten Räumen eingebettet. Bestehende Objekte mit `POST /v1/native/objects/{id}/reindex` und aktueller Revision migrieren. Bei der Suche `space_id: "ollama-local-v1"` übergeben. Modellwechsel innerhalb derselben Raum-ID wird abgelehnt; für ein neues Modell eine neue Provider-ID im Adapter definieren. Große Dokumente können Modellgrenzen überschreiten; Chunking ist noch nicht implementiert.

## Dokumentation

- [Architektur](docs/ARCHITECTURE.md)
- [Sicherheitsmodell](docs/SECURITY.md)
- [HTTP-API](docs/API.md)
- [Roadmap und offene Funktionen](docs/ROADMAP.md)
- [Prüfstatus](docs/VALIDATION.md)
- [Experimentelle Strategien](research/README.md)

## Wesentliche Grenzen

Die lokale Speicherung verwendet vollständige Snapshots im Klartext und behält archivierte Daten. Automatische Anonymisierung, physische Löschung, binärer Originaldateispeicher, räumliche Graphansicht und automatische Wissensreorganisation stehen noch aus. Die Objektliste ist paginiert. Die Suche liest sichtbare Objekte blockweise und liefert die besten Treffer. Ihre Laufzeit wächst mit dem Bestand. Weitere Entwicklungsziele stehen in der [Roadmap](docs/ROADMAP.md).

## V0.2 zusätzlich

- Textimport mit Vorschau, UTF-8, Markdown, CSV und JSON.
- Gerichtete Graph-Traversierung, zeitbezogene Suche, Archivliste und Revisionsübersichten.
- Persistenter Event-Cursor für zukünftige Personal-OS-/ARCS-Integrationen.
- Semantik-Reset, einfache 2D-Projektion, Schutz vor Wiederauftauchen alter Projektionskanten.
- Lokaler MCP-stdio-Prototyp (siehe docs/MCP.md), erweiterte Weboberfläche.
- Integrationstests für Rollen, Revisionen, Suche, Graph und Wiederherstellung.

## Prüfung zuhause

1. Bei vorhandenen Daten eine Sicherung erstellen und prüfen.
2. `bash scripts/check.sh` ausführen.
3. Mit separater Testdatenbank starten und Reader-/Cloud-Rolle gegen Owner testen.
4. MCP separat prüfen, dann echte Daten importieren.

Kein produktionsreifes oder sicherheitszertifiziertes Release.
# AKS
