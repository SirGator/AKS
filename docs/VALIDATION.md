# Prüfstatus V0.2

## Geprüft

```bash
bash scripts/check.sh
cargo build --workspace --bins --locked
```

- Der Workspace baut mit `Cargo.lock`. Alle 27 Tests bestehen. Die Tests decken unter anderem die Wiederherstellung mit archivierten Beziehungszielen sowie Liste und Suche mit 2.050 Objekten ab.
- Die SQLite-Migration auf Version 3 wurde mit Testdaten aus Schema-Version 1 und einer aktiven Freigabe aus Version 2 geprüft.
- Die HTTP-Tests prüfen die fünf Policy-Dimensionen, die Lebensdauer von Freigabe-IDs, Graphkanten nach einer erneuten Freigabe und die Kompatibilitätsrouten. Dazu gehören Versionskonflikte und getrennte Mutationen der Repräsentationen.
- Der Studio-Ablauf von paginierter Liste und Bearbeitung bis Archiv und Wiederherstellung sowie der JSON-Rundlauf wurden gegen den HTTP-Router geprüft. Der SQLite-Test prüft ein Online-Backup aus der geöffneten WAL-Datenbank und die Wiederherstellung von Historie, Freigaben und Änderungsrechten in einer separaten Datei.
- `aks-mcp` beantwortet `initialize` und `tools/list` über stdio. JavaScript- und Shell-Syntax sowie die API-Auswahl der Weboberfläche für alle vier Rollen wurden geprüft.
- Ein Node-DOM-Test mit HTTP-Fixtures prüfte Anmelden, Anlegen, Suche, Bearbeitung, Beziehungsgraph, Revision, Archiv, Wiederherstellung, JSON-Rundlauf und Leseransicht der Oberfläche.

## Offene Laufzeitprüfungen

Die Umgebung blockiert lokale TCP-Sockets. Der Start erreichte mit und ohne Ollama-Konfiguration die Socket-Bindung. Das Browser-Plugin war nicht verfügbar und Playwright konnte ohne eine installierte Chromium-Laufzeit nicht starten. Der gerenderte Browserdurchlauf, MCP-Aufrufe über HTTP, ein laufendes Ollama-Modell und Docker bleiben als Live-Prüfungen offen. Migration und Wiederherstellung wurden mit Testdaten geprüft.
