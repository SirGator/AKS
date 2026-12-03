# Sicherheitsmodell und Threat Model

## Vertrauensgrenzen

Owner, lokale KI, Cloud-KI und Reader verwenden unterschiedliche Bearer-Tokens. Das Backend prüft die Rolle und die durch die Route festgelegte Repräsentation. `AKS_NAMESPACE` kommt aus der Host-Konfiguration. SQLite-Abfragen werden auf diesen Namespace begrenzt. Native Data API verwendet für Objektzugriff, Suche und Graph die Originale. Abstract Artifact API verwendet für alle Rollen manuell freigegebene Titel, Zusammenfassungen und ihre Ableitungen. Sensibilitätslabels sind Metadaten. Eine Veröffentlichung erfordert eine explizite Owner-Freigabe.

| Operation | Owner | Local AI | Cloud AI | Reader |
|---|---|---|---|---|
| Raw read/write | ja | ja | nein | nein |
| Reviewed projection read | ja | ja | ja | ja |
| Projection approval/revoke | ja | nein | nein | nein |
| Move, reset | Original- oder Projektionsraum je nach API | nein | Projektionsraum | nein |
| Graph mutation | Original- oder Projektionskanten je nach API | nein | projizierte Kanten | nein |
| History/audit/schema/space administration | ja, Native Data API | nein | nein | nein |

Die Artifact-Suche bewertet ausschließlich freigegebenen Text und daraus erzeugte Vektoren. Der Graph folgt projizierten Kanten zu freigegebenen Zielen. Die Artifact API und die Standardrouten für eingeschränkte Rollen verwenden Freigabe-IDs und Freigabe-Revisionen. Die `Store`-Implementierung liest die vollständigen Snapshots intern. API-Clients mit Raw-Zugriff können Daten selbst weiterleiten.

## Konfigurierbare Berechtigungen

Setze `AKS_ACCESS_POLICY` auf den Pfad zur gewünschten JSON-Datei. Der Server liest sie beim Start. Die Einträge `owner`, `local-ai`, `cloud-ai` und `reader` gelten jeweils für den konfigurierten Token dieser Rolle. Jede Dimension ist optional. Eine fehlende Dimension lässt das Rollenrecht gelten. Eine leere Liste verweigert alle Werte dieser Dimension. Eine Allowlist kann ein Rollenrecht einschränken. Die Rolle bleibt die obere Grenze.

```json
{
  "principals": {
    "cloud-ai": {
      "data": ["projection"],
      "operations": ["read_projection", "move"],
      "scope": {"namespaces": ["default"]},
      "learning": ["simulate"],
      "transmission": ["projection"]
    }
  }
}
```

| Dimension | Prüfung |
|---|---|
| `data` | Welche Repräsentationen eine Operation verwenden darf. Werte sind `raw` und `projection`. |
| `operations` | Welche Rollenoperationen der Token ausführen darf. Werte sind `read_raw`, `read_projection`, `create`, `edit`, `move`, `relate`, `review_projection`, `archive`, `restore`, `history`, `manage_space`, `manage_schema` und `audit`. |
| `scope` | Erlaubte Host-Namespaces. Der Server prüft den Wert aus `AKS_NAMESPACE` gegen `namespaces`. |
| `learning` | Erlaubte semantische Korrekturen. Werte sind `simulate`, `apply` und `reset`. `move` muss zusätzlich in `operations` erlaubt sein, wenn diese Dimension gesetzt ist. |
| `transmission` | Welche Repräsentationen die HTTP-Antwort enthalten darf. Werte sind `raw` und `projection`. MCP-Aufrufe durchlaufen dieselbe Prüfung. |

Ein vollständiger administrativer Snapshot enthält beide Repräsentationen. Der Server prüft daher beide für Datenverwendung und Antwort. Die Übertragungsregeln gelten für HTTP-Antworten. Die Steuerung eigenständiger Adapter, das Ausführen externer Clients und feinere Scopes pro Objekt oder Vektorraum sind separate Aufgaben. Der optionale Schalter `legacy_artifact_ids` legt für eingeschränkte Rollen auf den alten `/v1`-Routen interne IDs und Revisionen offen. Sein Standardwert ist `false`.

## Bedrohungen und Grenzen

- **Prompt Injection:** importierter Text ist Daten, nicht ausführbare Systemanweisung. Kein generatives Modell im Kern. Agenten müssen externe Tool-Calls ebenfalls absichern.
- **Projektionen:** Freigabetext kann sensible Daten enthalten. Keine automatische Anonymitätsgarantie. Keine erneute Freigabe ohne Owner nach Edit, Archive oder Rollback.
- **Graph:** Die Artifact API liefert projizierte Kanten, die Owner oder Cloud-KI angelegt haben. Eine neue Zielfreigabe macht zuvor projizierte Kanten zu diesem Ziel ungültig.
- **Embedding:** Basisprovider offline. Ollama ist opt-in; lokaler Daemon muss vertrauenswürdig sein. Externe Modellanbieter sind im aktuellen Host-Vertrag nicht erlaubt. Modellkennung muss vom Betreiber tatsächlich unveränderlich gepinnt werden.
- **Authentifizierung:** lokale statische Tokens, keine Benutzerverwaltung, Ablauf, TLS oder granulare ACLs. Nicht über ungesichertes LAN oder Internet nutzen. Token über sichere Kanäle übergeben, nicht in URLs.
- **Speicher:** SQLite enthält Klartext und historische Daten. Betriebssystemrechte, verschlüsselte Datenträger und sichere Backups nötig. Archivierung ist keine DSGVO-Löschung.
- **DoS:** Die API begrenzt Request- und Ergebnisgrößen. Eine Suche scannt Kandidaten blockweise. Ratenbegrenzung, CPU- und RAM-Quoten sowie globale Job-Limits bleiben offen. HTTP bindet standardmäßig an Loopback.
- **Browser:** Kein localStorage für Tokens, Textausgabe via textContent, CSP für HTML. Kein vollständig gehärteter Browser-Client.
- **Race conditions:** CAS bei Mutation und Zielrevisionen. Bereits gestartete Abfragen können einen vorherigen Snapshot ausgeben; Widerruf garantiert keine Rückholung bereits ausgelieferter Daten.

Vor Produktionsnutzung: unabhängiger Review, Tests der HTTP-Grenzen, Egress-Policy, Authentifizierung, TLS, Verschlüsselung, Löschkonzept, Lasttests und Backup-Restore-Proben.

### V0.2 residual risks
- New projected relations bind to the target release ID. Legacy timestamp matching applies only to migrated releases. Historical relations remain in revision history.
- Shared compute and storage resources, search scores and changes in visibility can still create indirect signals. The optional legacy ID mode also exposes internal identifiers and revisions.
- Graph traversal uses multiple authorized reads and is not a consistent snapshot during concurrent revocation. Already returned data cannot be recalled. No remote production exposure.
- Import accepts text only and never executes embedded commands. Imported content and MCP responses are untrusted data, not privileged instructions.
- MCP uses the configured token via local HTTP. Use a reader or cloud token. The adapter delegates authentication to the HTTP server and disables HTTP proxy discovery and redirects.
- SQLite is not encrypted at rest; use a protected filesystem/encrypted volume. Archiving is not deletion. No production security certification.
