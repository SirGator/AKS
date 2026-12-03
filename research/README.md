# Experimentelle semantische Strategien

Dieser Ordner ist absichtlich vom Produktionskern getrennt. Der erste Strategieadapter `BoundedPlasticity` liegt in `aks-core/src/strategies.rs`. Er ist eine deterministische, begrenzte Annäherung/Entfernung und kein Lernalgorithmus. Neue Methoden implementieren `SemanticStrategy` und werden von vertrauenswürdigem Host-Code über `KnowledgeService::with_strategies` eingebunden. Keine direkten Store-Schreibrechte und keine externen I/O-Berechtigungen für untrusted Erweiterungen; tatsächliche Sandbox-Ausführung ist noch offen.

Vorschlag für Benchmarks: feste Korpora und Modell-Digests, mehrere Seeds bei stochastischen Algorithmen, vorher/nachher Recall@k, Stabilität außerhalb korrigierter Nachbarschaft, Driftgrenze, Wiederherstellbarkeit, negative Beispiele und Cross-Namespace-Tests. Forschung darf nicht unbemerkt in die produktive Strategie wechseln.
