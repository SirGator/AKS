# Roadmap und Implementierungsstatus

## 0.1 — Basis
Domain, Store, Policy, manuelle Projektion, Embedding-Ports, zwei lokale Hash-Räume, optionaler lokaler Ollama-Provider, adaptive Vektoren, Graph, Revisionen, Audit, REST, Web-UI, Integrationstests.

## 0.2 — Nutzbarkeit und Datenmodell
- Reproduzierbarer Build mit `Cargo.lock`, HTTP-Router-Test und Persistenztests vorhanden.
- Native Data API und Abstract Artifact API mit expliziter Repräsentation implementiert. Die Weboberfläche wählt nach Rolle. MCP greift auf freigegebene Artefakte zu.
- Binary/FileStore-Port mit Hash, MIME, Chunking, Extraktionsadaptern (Markdown/PDF/HTML), Objekt-Herkunft; Größen- und Dekompressionslimits.
- Vollständige Objektvalidierung über versionierte JSON-Schema-Verträge, Felderweiterungen und Migration.
- Normalisierte Tabellen für Vektoren/Graph/Revisions-Deltas; FTS5 oder austauschbarer Vektorindex mit vollständigen Berechtigungsfiltern, Paginierung.
- Freigabe-IDs, Freigabe-Revisionen und daran gebundene Projektionskanten sind implementiert. Eine einheitliche Snapshot-Sicht für Graphabfragen steht aus.
- AKS Studio unterstützt Objektbearbeitung, Graphnavigation, Historie, Archiv und JSON-Import/Export. Backup, Integritätsprüfung und Restore sind als lokale Kommandos verfügbar. Eine räumliche Ansicht und Verwaltungsoberflächen für Vektorräume stehen aus.
- MCP und SDK als dünne Adapter zu den bestehenden autorisierten Operationen.

## 0.3 — Sicherheit und Integration
- Textbasierte Token-Policy für Data, Operation, Namespace-Scope, Learning und Transmission ist implementiert. Scopes pro Objekt und Raum, Delegation, Tokenrotation und Genehmigungen stehen aus.
- Projektionen als explizite Artefakte (Policy-Entscheidung, Transformation, Provenienz und Freigabeversion). Kein Leak über Rohvektoren, Metadaten, Zähler oder Fehlerdetails; Informationsfluss- und Seitenkanaltests.
- Egress-Kontrolle auch für lokale Adapter, Secret Management, Verschlüsselung, vollständige Löschung inkl. Indizes und Retention/Backup-Regeln.
- Persistenter Job-/Outbox-Worker, Idempotenz, Wiederholungen, Quotas, Metriken.
- Personal OS und ARCS Integrationen, getrennte Import-/Export-Schnittstellen, versionierte API-Verträge, Sync/Conflict Resolution.

## 0.4 — Semantische Forschung
- Adaptive Korrekturen als versionierte Constraints; kontextabhängige Räume; Konzepte und räumliche GUI getrennt.
- Owner-genehmigter Transfer zwischen Projektions- und Originalraum. Keine direkten Rohvektor-Änderungen durch Cloud-KI.
- Korrekturerkennung und generalisierendes Lernen zunächst im Sandbox-Adapter, Vorschläge und Simulation statt automatischer Mutation.
- Qualitätsbenchmarks (Recall@k, Precision@k, Ranking, Drift, Widersprüche, Reorganisation), Sicherheitsregression, Performance- und Recovery-Messungen.
- Formalisierung kritischer Invarianten in Lean optional.

## Akzeptanzkriterien vor Verwendung echter Daten
Reproduzierbarer Build; alle Integrationstests grün; vollständige API-Autorisierungstests; Modellwechsel ohne stille Datenverfälschung; Widerruf/Restore korrekt; Wiederherstellung aus Backup nachgewiesen; dokumentierte Sicherheits- und Löschgrenzen. Keine dieser Anforderungen gilt allein durch Existenz von Code als erfüllt.

## V0.2 Fortschritt
Textimport, Event-Cursor, Graph-Traversierung, temporale Suche, räumliche Baseline, semantischer Reset, Revisionsliste und ein MCP-stdio-Adapter sind implementiert. Die Objektliste nutzt SQLite-Indizes und die Suche scannt vorhandene Daten blockweise. PDF/OCR, native Blob- und Chunk-Speicherung, produktionsreife Rollen-/Capability-Verwaltung, indexierte Suche und adaptive Lernverfahren bleiben offen.
