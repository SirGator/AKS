# REST API v1

Die Standardadresse ist `http://127.0.0.1:8080`. Beide API-Familien verwenden JSON und `Authorization: Bearer <Token>`. Änderungen an bestehenden Objekten verlangen `expected_revision`. Die API meldet bei Revisionskonflikten 409, bei ungültigen Daten 400, bei fehlendem Recht 403, bei unsichtbaren oder fehlenden Ressourcen 404, bei Limits 413 und bei nicht verfügbaren Providern 503. `GET /health` meldet den Prozessstatus ohne Token.

| API-Familie | Präfix | Zugriff |
|---|---|---|
| Native Data API | `/v1/native` | Owner und lokale KI. Objektzugriff, Suche und Graph verwenden Originaldaten. |
| Abstract Artifact API | `/v1/artifacts` | Alle vier Rollen können freigegebene Projektionen lesen. Owner und Cloud-KI dürfen innerhalb der Projektionsrepräsentation semantische Korrekturen und Kanten verwalten. |
| Rollenbasierte Kompatibilität | `/v1` | Owner und lokale KI nutzen Originaldaten. Cloud-KI und Reader verwenden standardmäßig Freigabe-IDs und Freigabe-Revisionen. `GET /v1/me` liefert die Identität für die Auswahl der API-Familie. |

## Native Data API

| Methode/Pfad | Body / Ergebnis |
|---|---|
| GET `/me` | Identität und Rolle |
| GET `/objects?limit=100&offset=0` | Bis 100 sichtbare Objekte, zuletzt aktualisierte zuerst |
| POST `/objects` | CreateObject → ObjectView |
| GET `/objects/{id}` | ObjectView |
| PUT `/objects/{id}` | `{expected_revision,data: CreateObject}` |
| POST `/search` | `{query,space_id?,kind?,limit?,mode?}`; modes `lexical`, `semantic`, `hybrid` |
| GET `/objects/{id}/projection` | Aktuelle Freigabe zur Prüfung durch den Owner. Ohne Freigabe liefert die Route `null`. |
| PUT `/objects/{id}/projection` | `{expected_revision,title,summary}`. Die Antwort enthält `release.id` und `release.revision`. |
| DELETE `/objects/{id}/projection` | `{expected_revision}` |
| POST `/objects/{id}/move` | `{expected_revision,target_id,space_id,direction,strength,dry_run}` |
| GET `/objects/{id}/relations` | Sichtbare Kanten |
| POST `/objects/{id}/relations` | `{expected_revision,target,kind}` |
| DELETE `/objects/{id}/relations/{edge}` | `{expected_revision}` |
| POST `/objects/{id}/archive` | `{expected_revision}` |
| POST `/objects/{id}/restore` | `{expected_revision,from_revision}`. Beziehungen zu archivierten Zielen werden wieder sichtbar, sobald das Ziel wiederhergestellt ist. |
| GET `/objects/{id}/history/{revision}` | Für Owner. Vollständiger administrativer Snapshot einschließlich Freigabe und Vektoren beider Repräsentationen. |
| POST `/objects/{id}/reindex` | `{expected_revision}` |
| GET `/audit` | Owner: letzte 100 Ereignisse |
| GET `/schemas` | Raw-berechtigte Clients: Schemata |
| POST `/schemas` | Owner: `{kind,version,required_metadata,description}` |
| GET `/spaces` | Raum-Deskriptoren |
| POST `/spaces/{id}` | Owner: bereits installierten Provider aktivieren |

## Abstract Artifact API

| Methode/Pfad | Body / Ergebnis |
|---|---|
| GET `/me` | Identität und Rolle |
| GET `/objects?limit=100&offset=0` | Bis 100 freigegebene Projektionen, zuletzt geänderte Freigaben zuerst |
| GET `/objects/{id}` | Freigegebener Titel und Zusammenfassung mit Freigabe-ID und Freigabe-Revision |
| POST `/search` | `{query,space_id?,limit?,mode?}` sucht in freigegebenen Projektionen und ihren Vektoren. |
| POST `/graph` | `{root,depth?,limit?}` traversiert freigegebene Knoten und projizierte Kanten. |
| POST `/objects/{id}/move` | `{expected_revision,target_id,space_id,direction,strength,dry_run}` verschiebt den adaptiven Projektionsvektor. |
| POST `/objects/{id}/semantic/reset` | `{expected_revision,space_id,representation:"projection"}` setzt den adaptiven Projektionsvektor zurück. |
| GET `/objects/{id}/relations` | Sichtbare Projektionskanten |
| POST `/objects/{id}/relations` | `{expected_revision,target,kind}` erzeugt eine Projektionskante zwischen freigegebenen Knoten. |
| DELETE `/objects/{id}/relations/{edge}` | `{expected_revision}` entfernt die angegebene Projektionskante. |

In der Artifact API verwenden Pfade, `root`, `target` und `target_id` Freigabe-IDs. Treffer, Graphknoten und Kantenendpunkte liefern dieselben IDs. `expected_revision` bezieht sich auf die Revision der Freigabe. Sie beginnt bei 1. Änderungen an projizierten Vektoren und Kanten erhöhen die Freigabe-Revision. Die ID gilt bis zum Widerruf oder bis eine neue Freigabe die alte ersetzt. `GET /health` meldet dafür `contract_version: 2`.

Freigabe und Widerruf laufen über die Native Data API und sind dem Owner vorbehalten. Bearbeitung, Archivierung und Wiederherstellung entziehen die aktuelle Freigabe. Beim Upgrade erhalten aktive Freigaben automatisch eine ID und Revision 1. Clients können aktuelle IDs über `GET /v1/artifacts/objects` oder die Suche laden.

Ältere Cloud- und Reader-Clients, die über `/v1` auf Objekt-IDs und interne Revisionen angewiesen sind, können vorübergehend `"legacy_artifact_ids": true` in der Server-Policy verwenden. Dabei liegen auf diesen Kompatibilitätsrouten interne IDs und Revisionen offen. `/v1/artifacts` verwendet in beiden Einstellungen Freigabe-IDs. [Sicherheitsmodell](SECURITY.md)

## Beispiel (Bash)

```bash
base=http://127.0.0.1:8080/v1/native
curl -sS "$base/objects" -H "Authorization: Bearer $AKS_OWNER_TOKEN" \
  -H 'Content-Type: application/json' -d '{"kind":"claim","title":"Komplexitätstheorie","content":"P und NP sind Komplexitätsklassen.","metadata":{"status":"reference"},"sensitivity":"internal"}'
curl -sS "$base/search" -H "Authorization: Bearer $AKS_OWNER_TOKEN" \
  -H 'Content-Type: application/json' -d '{"query":"Komplexitätstheorie","mode":"hybrid"}'
```

Raw-Antwort: `{ "visibility": "raw", "object": {...} }`. Projected-Antwort: `{ "visibility": "projected", "id": "...", "revision": 2, "title": "...", "summary": "..." }`.

Weitere Felder von CreateObject: `schema_version` (Standard 1), `metadata` (Objekt/null), `evidence` (Liste mit source, locator?, note?), `valid_from` / `valid_until` (ISO-Zeitstempel), `sensitivity` (`public`, `internal`, `restricted`). Die zeitliche Suche unter `/search/temporal` filtert nach diesem Gültigkeitsintervall.

`move.direction`: `towards` / `away`; `strength`: 0 bis 0.25, zusätzlicher Driftdeckel. `dry_run`: true simuliert ohne Commit. Eine erfolgreiche Änderung liefert neue Revision. Nach jeder Mutation Objekt neu lesen; konkurrierende Änderungen niemals mit blindem Retry überschreiben.

Der [MCP-Adapter](MCP.md) verwendet die Abstract Artifact API.

## Weitere Routen der Native Data API

| Method / path | Contract |
|---|---|
| POST `/import/preview` | `{name,media_type,text,sensitivity?}` → CreateObject, no mutation |
| POST `/import` | Same body → ObjectView, single atomic create |
| GET `/archived?limit=100&offset=0` | Owner only, archived object metadata and content |
| GET `/objects/{id}/revisions?before=10&limit=100` | Owner only, descending revision summaries; before is exclusive |
| GET `/events?after=0&limit=100` | Owner-only durable event cursor; persist next_after after processing; consumers must deduplicate |
| POST `/graph` | `{root,depth?,limit?}` → directed reachable visible nodes and edges (max 5 levels, 200 nodes, 2000 edges) |
| POST `/search/temporal` | `{search:{query,mode?,...},valid_at:"2030-01-01T00:00:00Z"}` → raw-only valid-at filtering, inclusive boundaries |
| POST `/objects/{id}/semantic/reset` | `{expected_revision,space_id,representation:"raw"}` für Owner |
| POST `/spatial` | `{space_id,limit?}` → owner-only 2D coordinates, top-variance axes, no semantic distance guarantee |

Text import supports UTF-8 plain text, Markdown, CSV (stored as text), and syntactically valid JSON. Studio's native JSON export uses `{"format":"aks-object-v1","object":{...}}`, with a CreateObject body inside `object`. Imports of that format create a new record using the supplied schema and import sensitivity. The input file limit is 256 KiB. Graph reads are not a transactionally consistent multi-object snapshot under concurrent edits. Lexical search does not call an embedding model. New projected edges bind to the target release ID. A migrated edge can remain visible during its migrated target release when its stored approval timestamp matches.
