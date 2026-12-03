# Architektur V2 · Umsetzungsschnitt 0.1

## Ziel
AKS verwaltet ursprüngliches Wissen, semantische Repräsentationen, explizite Beziehungen und kontrollierte KI-Zugriffe als getrennte Konzepte. Der Kern bleibt unabhängig von Personal OS, ARCS, Frontend, Datenbank und Embedding-Modell.

```mermaid
flowchart TD
  A[Standalone Web] --> N[Native Data API]
  A --> X[Abstract Artifact API]
  M[MCP stdio] --> X
  P[Personal OS] -.-> N
  R[ARCS / externe Agenten] -.-> X
  N --> AUTH[Identity / Policy]
  X --> AUTH
  AUTH --> APP[KnowledgeService: Commands / Queries]
  APP --> PROJ[Projection provider]
  APP --> SEM[Embedding / Semantic strategy]
  APP --> SEARCH[Search strategy]
  APP --> VAL[Invariant verifier]
  APP --> STORE[Store port]
  STORE --> SQL[SQLite: snapshots / revisions / events]
  SEM --> LOCAL[Hash baseline / local Ollama]
  APP -. future .-> EXT[Adapter interfaces: index / extraction / event consumers]
```

## Workspace und Abhängigkeiten

| Crate | Verantwortung | Darf abhängen von |
|---|---|---|
| `aks-domain` | DTOs, Typen, Fehler, Validierung | Externe Basisbibliotheken |
| `aks-core` | Ports, Policy, KnowledgeService, Versionierung, Search, Plasticity, Graph | domain |
| `aks-sqlite` | Persistenz, ACID, SQL-Migration, CAS | domain, core ports |
| `aks-embedding` | Lokale Vektorisierung | domain, core ports |
| `aks-server` | HTTP, Identity, Web-UI, Dependency Injection | alle |

Modularer Monolith: weniger Deployments und Transaktionsprobleme. V2-Engines sind logische Verantwortlichkeiten, keine 17 separat laufenden Prozesse. `core/src/ports.rs` bildet stabile Erweiterungspunkte. Die Service-Methoden sind die einzige vorgesehene externe Mutationsoberfläche. Direktzugriff auf Store ist nur vertrauenswürdigem Host-Code erlaubt.

## Kanonische Daten und Ableitungen

| Modell | Inhalt |
|---|---|
| KnowledgeObject | stabile ID, Namespace, Revision, Typ, Schema, Text, Metadaten, Sensibilität, Quellen, Gültigkeit |
| VectorState | Objekt-ID, Raum-ID, Repräsentation, Revision, Basisvektor, adaptiver Vektor |
| Projection | geprüfter Titel und Zusammenfassung, Freigabeidentität und Zeitpunkt |
| Relation | gerichtete typisierte Kante, Repräsentation, Ziel-ID |
| Schema | unveränderliche Kombination aus Typ + Version |
| Space | unveränderliche Modellkennung, Version, Dimension, Distanzmetrik |
| Event | Verursacher, Operationsart, Objekt und Revision |
| Snapshot | kanonische Version aller oben zu einem Objekt gehörenden Daten |

Originalinhalte werden nicht durch semantische Operationen verändert. Die Basisvektoren werden nur bei Inhaltsbearbeitung, Freigabe oder Reindexierung neu abgeleitet. Bei Inhaltsbearbeitung werden adaptive Korrekturen verworfen, um veraltete Repräsentationen zu vermeiden. Reindex behält Anpassungen bei exakt unverändertem Basisvektor. Semantische Räume sind kompatibel, wenn Provider, Modellversion, Dimension und Metrik übereinstimmen. Die momentane Registry ist namespaceweit; Raum-ID ist zugleich Provider-ID. Kontext- und Konzeptvektoren sowie Display-Koordinaten sind Erweiterungen, noch keine ausgeführten Modelle.

## Transaktionsablauf

1. Identität aus der externen Schnittstelle; Policy und Sichtbarkeit prüfen.
2. Aktuellen Snapshot und ggf. Zielobjekt laden; erwartete Revision prüfen.
3. Neues Modell erstellen, Parameter und Invarianten prüfen.
4. Store-Transaktion: aktuelle Revision und alle Zielabhängigkeiten vergleichen.
5. Snapshot, historische Revision, Event atomar schreiben.
6. Query liest kanonischen Snapshot direkt; zukünftige Indexprojektion konsumiert persistente Events.

Die persistente Event-Tabelle ist Audit-Log und Ausgangspunkt einer zukünftigen Outbox. Noch kein Worker, Acknowledgement oder Event-Delivery-Protokoll. Da aktuelle Suche direkt auf dem Store arbeitet, ist kein asynchroner Index notwendig.

## Invarianten

- Stabile IDs und Namespace über alle Revisionen; monotone Revisionen; keine stillen Überschreibungen.
- Jede Mutation durch autorisierte Operation und im selben Commit mit Audit-Ereignis.
- Vektorwerte endlich, nicht null, dimensionskonsistent; Cosinus zur Basis mindestens 0,5.
- Basisvektor und Originalinhalt bei Verschiebung unverändert.
- Keine ungeprüfte Ausgabe der Originaldaten an Cloud-/Reader-Principals.
- Projektionen müssen zur aktuellen Revision gehören; Inhaltsänderung widerruft Freigabe.
- Cloud-Verschiebung und Cloud-Kanten beeinflussen ausschließlich den Projektionsraum. In der Kompatibilitäts-API sieht der Owner beide Kantentypen und seine Vektorsuche verwendet den Originalraum. Für die Übernahme von Cloud-Korrekturen in den Originalraum ist ein kontrollierter Reconciliation-Workflow vorgesehen.
- Die Native Data API fixiert Objektzugriff, Suche, Graph und semantische Mutationen auf die Originalrepräsentation. Die Abstract Artifact API fixiert dieselben Operationen für jede Rolle auf freigegebene Projektionen. Der Owner kann über die Native Data API vollständige Revisionen administrativ einsehen.
- Rollback erzeugt neue Revision; alte Freigaben werden nicht automatisch wieder aktiviert.
- Keine Gleichsetzung von semantischer Nähe, logischer Beziehung und Wahrheit.
- Forschungsstrategien können nur über definierte Ports integriert werden; Basisvalidierung bleibt aktiv.

## Erweiterungsstrategie

**Stabil:** Domain-Identitäten, Versionen, Rechte, Transaktionsvertrag, Sichtbarkeitsregeln. **Austauschbar:** Datenbank, Embedding-Modell, Suche, Plasticity, Projektion, externe Adapter. **Experimentell:** automatische Reorganisation, Lernregeln, Konzeptbildung, emergente Organisation.

Neue Provider werden durch vertrauenswürdigen Host-Code registriert, nicht als beliebiger Code-Upload per API. Der nächste Schritt ist die Trennung von internen Typen und versionierten Wire-Schemas, danach strukturierte Plugin-Manifeste mit Capability- und Egress-Beschränkung.

## Nicht entschiedene Architekturfragen

- Wann ist eine adaptive Korrektur semantisch richtig? Welche Benchmarks messen das?
- Wie werden lokale Korrekturen in den Originalraum übertragen, ohne vertrauliche Vektoren offenzulegen?
- Welche Projektionen können automatisch erstellt und welche müssen menschlich geprüft werden?
- Wie werden mehrere Geräte bei Offline-Konflikten zusammengeführt?
- Welche Daten dürfen tatsächlich dauerhaft gelöscht werden, einschließlich Historie und Backups?

## V0.2 additive implementation

`aks-core::extensions` adds bounded UTF-8 extraction, temporal queries, graph traversal, revision/event browsing, semantic reset and spatial coordinates. `SpatialStrategy` and `LearningStrategy` are extension contracts; learning returns proposals rather than authority to mutate data. The local stdio MCP adapter is a separate executable and uses the same REST authentication, never the canonical store. Older relation snapshots decode with a null target-release marker. Old projected edges are conservatively hidden after upgrade. Core transactions remain the only normal mutation path.

SQLite schema version 2 adds indexes for the recent-object list and ID-ordered scans. Search reads one page at a time and keeps only the highest-ranked results. Pages can reflect different committed states during concurrent changes.

SQLite schema version 3 assigns opaque IDs and independent revision counters to active releases. The server applies the configured token grants before calling the core. Native operations and artifact operations share canonical transactional revision checks.

Next extension seams: scoped capabilities per object and semantic space, atomic graph snapshot reads, indexed search, blob storage with transactional references, document chunking, durable job processing, stronger identity management and policy-filtered event streams. Current event cursor is owner-only and is not an exactly-once broker. Automatic learning remains isolated research. The raw and projected vector spaces stay separate; no automatic reconciliation.
