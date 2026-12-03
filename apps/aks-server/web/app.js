'use strict';

const $ = id => document.getElementById(id);
const PAGE_SIZE = 30;
const DEFAULT_SPACE = 'baseline-v1';
const roles = { owner: 'Owner', local_ai: 'Lokale KI', cloud_ai: 'Cloud-KI', reader: 'Leser' };
const builtInKinds = ['note', 'document', 'claim', 'hypothesis', 'concept', 'code', 'task', 'event', 'person', 'artifact', 'dataset', 'observation'];
const builtInSchemas = builtInKinds.map(kind => ({ kind, version: 1 }));
const editors = ['kind', 'sensitivity', 'title', 'content', 'metadata', 'evidence', 'validFrom', 'validUntil'];
const panels = { graph: 'tabGraph', history: 'tabHistory', release: 'tabRelease', semantic: 'tabSemantic' };

let token = '';
let role = null;
let current = null;
let mainView = 'welcome';
let panel = 'graph';
let collection = 'library';
let offset = 0;
let editing = null;
let originalDraft = '';
let pendingImport = null;
let selectedRevision = null;
let historyCursor = null;
let schemas = builtInSchemas;
let libraryObjects = [];
let graphObjects = [];
let busy = false;

const canEdit = () => role === 'owner' || role === 'local_ai';
const canManage = () => role === 'owner' || role === 'cloud_ai';
const objectPath = object => '/objects/' + object.id;
const owned = () => role === 'owner';

function apiBase(path) {
  if (path === '/me') return '/v1';
  return canEdit() ? '/v1/native' : '/v1/artifacts';
}

async function api(path, method = 'GET', body) {
  const headers = { Authorization: 'Bearer ' + token };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  const response = await fetch(apiBase(path) + path, {
    method, headers, cache: 'no-store',
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();
  let data;
  try { data = JSON.parse(text); } catch { data = { error: text }; }
  if (!response.ok) {
    if (response.status === 403) throw new Error('Zugriff verweigert. Prüfe Token und Berechtigungen.');
    if (response.status === 404) throw new Error('Dieses Objekt oder diese Freigabe ist nicht verfügbar.');
    if (response.status === 409) throw new Error('Das Objekt wurde inzwischen geändert. Lade die aktuelle Revision, bevor du erneut speicherst.');
    throw new Error(data.error || `Anfrage fehlgeschlagen (${response.status}).`);
  }
  return data;
}

function status(message = '', error = false) {
  const feedback = $('status');
  feedback.textContent = message;
  feedback.dataset.error = String(error);
  feedback.hidden = !message;
}

function handle(work) {
  return async event => {
    event.preventDefault();
    if (busy) return;
    busy = true;
    $('workbench').setAttribute('aria-busy', 'true');
    status();
    try {
      await work(event);
    } catch (error) {
      status(error.message, true);
    } finally {
      busy = false;
      $('workbench').removeAttribute('aria-busy');
    }
  };
}

async function afterMutation(message, refresh) {
  status(message);
  try {
    await refresh();
  } catch (error) {
    status(`${message} Aktualisierung fehlgeschlagen. ${error.message}`, true);
  }
}

function button(text, work, options = {}) {
  const element = document.createElement('button');
  element.type = 'button';
  element.textContent = text;
  if (options.label) element.setAttribute('aria-label', options.label);
  if (options.className) element.className = options.className;
  element.onclick = handle(work);
  return element;
}

function appendText(parent, tag, text, className = '') {
  const element = document.createElement(tag);
  element.textContent = text;
  element.className = className;
  parent.append(element);
  return element;
}

function date(value) {
  if (!value) return '';
  return new Intl.DateTimeFormat('de-DE', { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(value));
}

function asObject(view) {
  if (view.visibility === 'raw') return { ...view.object, visibility: 'raw' };
  return { id: view.id, title: view.title, content: view.summary, revision: view.revision, visibility: 'projected' };
}

function refreshTargets() {
  const options = new Map([...libraryObjects, ...graphObjects].map(object => [object.id, object.title]));
  $('objectOptions').replaceChildren();
  for (const [id, title] of options) {
    const option = document.createElement('option');
    option.value = id;
    option.label = title;
    $('objectOptions').append(option);
  }
}

function showMain(name) {
  mainView = name;
  for (const id of ['welcome', 'documentView', 'editorView', 'importView']) $(id).hidden = id !== name;
}

function draft() {
  return JSON.stringify(editors.map(id => $(id).value));
}

function hasDraft() {
  return mainView === 'editorView' && originalDraft !== draft();
}

function leaveDraft() {
  return !hasDraft() || window.confirm('Ungespeicherte Änderungen verwerfen?');
}

window.addEventListener('beforeunload', event => {
  if (hasDraft()) {
    event.preventDefault();
    event.returnValue = '';
  }
});

function selectPanel(name) {
  panel = name;
  for (const [value, tab] of Object.entries(panels)) {
    $(`${value}Panel`).hidden = value !== name;
    $(tab).setAttribute('aria-pressed', String(value === name));
  }
}

function highlightSelection() {
  for (const element of $('results').querySelectorAll('button[data-object]')) {
    element.setAttribute('aria-current', String(element.dataset.object === current?.id));
  }
}

function updateRevision(revision) {
  if (revision === current.revision) return;
  $('historyResults').replaceChildren();
  $('revisionPreview').hidden = true;
  $('olderHistory').hidden = true;
  selectedRevision = historyCursor = null;
  current.revision = revision;
  $('documentMeta').textContent = `Revision ${revision} · ${current.id}`;
}

function showDocument(object, nextPanel = 'graph') {
  current = object;
  selectedRevision = null;
  historyCursor = null;
  graphObjects = [];
  $('documentTitle').textContent = object.title;
  $('documentType').textContent = object.archived ? 'Archiviert' : (object.kind || 'Freigegebenes Artefakt');
  $('documentMeta').textContent = [`Revision ${object.revision}`, date(object.updated_at), object.id].filter(Boolean).join(' · ');
  $('documentContent').textContent = object.content || 'Kein Inhalt';
  $('objectMetadata').hidden = object.visibility !== 'raw';
  $('metadataContent').textContent = object.visibility === 'raw' ? JSON.stringify({
    sensitivity: object.sensitivity, metadata: object.metadata, evidence: object.evidence,
    valid_from: object.valid_from, valid_until: object.valid_until,
  }, null, 2) : '';
  $('editDocument').hidden = !canEdit() || Boolean(object.archived);
  $('archiveDocument').hidden = !owned() || Boolean(object.archived);
  $('restoreDocument').hidden = !owned() || !object.archived;
  $('refreshDocument').hidden = Boolean(object.archived);
  $('tabGraph').hidden = Boolean(object.archived);
  $('tabHistory').hidden = !owned();
  $('tabRelease').hidden = !owned() || Boolean(object.archived);
  $('tabSemantic').hidden = !canManage() || Boolean(object.archived);
  $('relationForm').hidden = !canManage() || Boolean(object.archived);
  $('relationForm').reset();
  $('moveForm').reset();
  $('projectionForm').reset();
  $('releaseState').textContent = 'Nur die hier eingetragenen Inhalte werden freigegeben.';
  $('semanticResult').textContent = '';
  $('graphResults').replaceChildren();
  $('historyResults').replaceChildren();
  $('revisionContent').textContent = '';
  $('revisionPreview').hidden = true;
  $('olderHistory').hidden = true;
  refreshTargets();
  selectPanel(object.archived ? 'history' : nextPanel);
  showMain('documentView');
  highlightSelection();
}

async function openObject(id) {
  if (!leaveDraft()) return;
  showDocument(asObject(await api(`/objects/${id}`)));
}

function renderCollection(objects, nextCollection, pageOffset, hasNext, scores = []) {
  collection = nextCollection;
  offset = pageOffset;
  libraryObjects = objects.filter(object => !object.archived);
  const list = $('results');
  list.replaceChildren();
  for (const [index, object] of objects.entries()) {
    const item = document.createElement('li');
    const link = button('', async () => {
      if (object.archived) {
        if (leaveDraft()) showDocument(object);
      } else {
        await openObject(object.id);
      }
    });
    link.dataset.object = object.id;
    appendText(link, 'span', object.title, 'result-title');
    const score = scores[index];
    const label = score === undefined ? (object.kind || 'Artefakt') : `Trefferwert ${score.toFixed(2)}`;
    appendText(link, 'span', label, 'result-meta');
    item.append(link);
    list.append(item);
  }
  $('libraryEmpty').hidden = objects.length > 0;
  $('libraryEmpty').textContent = nextCollection === 'search' ? 'Keine Treffer.' : nextCollection === 'archive' ? 'Das Archiv ist leer.' : 'Keine Objekte auf dieser Seite.';
  $('recent').setAttribute('aria-pressed', String(nextCollection === 'library'));
  $('archiveList').setAttribute('aria-pressed', String(nextCollection === 'archive'));
  $('pagination').hidden = nextCollection === 'search' || (!pageOffset && !hasNext);
  $('previousPage').disabled = pageOffset === 0;
  $('nextPage').disabled = !hasNext;
  $('pageNumber').textContent = `Seite ${Math.floor(pageOffset / PAGE_SIZE) + 1}`;
  refreshTargets();
  highlightSelection();
}

async function loadCollection(nextCollection, pageOffset = 0) {
  const archive = nextCollection === 'archive';
  const rows = await api(`${archive ? '/archived' : '/objects'}?limit=${PAGE_SIZE + 1}&offset=${pageOffset}`);
  const objects = rows.slice(0, PAGE_SIZE).map(row => archive ? { ...row, visibility: 'raw' } : asObject(row));
  renderCollection(objects, nextCollection, pageOffset, rows.length > PAGE_SIZE);
}

function resetSession() {
  token = '';
  role = null;
  current = null;
  editing = null;
  originalDraft = '';
  pendingImport = null;
  selectedRevision = null;
  historyCursor = null;
  collection = 'library';
  offset = 0;
  schemas = builtInSchemas;
  libraryObjects = [];
  graphObjects = [];
  for (const id of ['editorForm', 'importForm', 'projectionForm', 'relationForm', 'moveForm', 'searchForm']) $(id).reset();
  $('kind').replaceChildren();
  for (const id of ['results', 'graphResults', 'historyResults', 'objectOptions', 'spaceOptions']) $(id).replaceChildren();
  for (const id of ['documentTitle', 'documentType', 'documentMeta', 'documentContent', 'metadataContent', 'revisionTitle', 'revisionContent', 'releaseState', 'semanticResult', 'importTitle', 'importContent', 'identity']) $(id).textContent = '';
  for (const id of ['searchForm', 'sessionInfo', 'libraryNav', 'newDocument', 'pagination']) $(id).hidden = true;
  $('sessionForm').hidden = false;
  $('libraryEmpty').hidden = false;
  $('libraryEmpty').textContent = 'Melde dich an, um Objekte zu öffnen.';
  $('welcomeTitle').textContent = 'Dein Wissensarbeitsplatz';
  $('welcomeText').textContent = 'Verbinde dich mit deinem AKS-Zugriffstoken.';
  showMain('welcome');
}

async function loadNativeOptions() {
  const [availableSchemas, spaces] = await Promise.allSettled([api('/schemas'), api('/spaces')]);
  if (availableSchemas.status === 'fulfilled') schemas = availableSchemas.value;
  if (spaces.status === 'fulfilled') {
    for (const space of spaces.value) {
      const option = document.createElement('option');
      option.value = space.id;
      $('spaceOptions').append(option);
    }
  }
}

$('sessionForm').onsubmit = handle(async () => {
  token = $('token').value.trim();
  try {
    const identity = await api('/me');
    role = identity.role;
    $('identity').textContent = `${roles[role] || role} · ${identity.namespace}`;
  } catch (error) {
    token = '';
    throw error;
  }
  $('token').value = '';
  $('sessionForm').hidden = true;
  for (const id of ['sessionInfo', 'searchForm', 'libraryNav']) $(id).hidden = false;
  $('newDocument').hidden = $('importDocument').hidden = $('kindFilter').hidden = $('timeFilter').hidden = !canEdit();
  $('archiveList').hidden = !owned();
  $('welcomeTitle').textContent = 'Bibliothek';
  $('welcomeText').textContent = canEdit() ? 'Wähle ein Objekt oder lege ein neues an.' : 'Wähle ein freigegebenes Artefakt.';
  const [library] = await Promise.allSettled([loadCollection('library'), canEdit() ? loadNativeOptions() : undefined]);
  if (library.status === 'rejected') throw library.reason;
});

$('disconnect').onclick = handle(() => {
  if (!leaveDraft()) return;
  resetSession();
  $('token').focus();
});
$('recent').onclick = handle(() => loadCollection('library'));
$('archiveList').onclick = handle(() => loadCollection('archive'));
$('previousPage').onclick = handle(() => loadCollection(collection, Math.max(0, offset - PAGE_SIZE)));
$('nextPage').onclick = handle(() => loadCollection(collection, offset + PAGE_SIZE));
$('searchForm').onsubmit = handle(async () => {
  const request = { query: $('query').value.trim(), mode: $('mode').value, space_id: $('searchSpace').value.trim() || DEFAULT_SPACE, limit: 100 };
  if (!request.query) throw new Error('Gib einen Suchbegriff ein.');
  const kind = $('searchKind').value.trim();
  if (canEdit() && kind) request.kind = kind;
  const time = canEdit() && $('searchTime').value;
  const hits = time
    ? await api('/search/temporal', 'POST', { search: request, valid_at: new Date(time).toISOString() })
    : await api('/search', 'POST', request);
  renderCollection(hits.map(hit => asObject(hit.view)), 'search', 0, false, hits.map(hit => hit.score));
  status(hits.length === 100 ? 'Die besten 100 Treffer werden angezeigt.' : `${hits.length} Treffer`);
});

function populateSchemas(object) {
  const key = (kind, version) => JSON.stringify([kind, version]);
  const target = key(object?.kind ?? 'note', object?.schema_version ?? 1);
  const choices = [...schemas];
  if (!choices.some(entry => key(entry.kind, entry.version) === target)) {
    const [kind, version] = JSON.parse(target);
    choices.push({ kind, version });
  }
  const select = $('kind');
  select.replaceChildren();
  for (const schema of choices) {
    const option = document.createElement('option');
    option.value = key(schema.kind, schema.version);
    option.textContent = schema.version === 1 ? schema.kind : `${schema.kind} · v${schema.version}`;
    select.append(option);
  }
  select.value = target;
}

function openEditor(object) {
  if (!leaveDraft()) return;
  editing = object;
  populateSchemas(object);
  $('editorTitle').textContent = object ? 'Objekt bearbeiten' : 'Neues Wissensobjekt';
  $('title').value = object?.title ?? '';
  $('content').value = object?.content ?? '';
  $('sensitivity').value = object?.sensitivity ?? 'internal';
  $('sensitivity').disabled = Boolean(object) && !owned();
  $('metadata').value = JSON.stringify(object ? object.metadata : {}, null, 2);
  $('evidence').value = JSON.stringify(object?.evidence ?? [], null, 2);
  $('validFrom').value = object?.valid_from ?? '';
  $('validUntil').value = object?.valid_until ?? '';
  $('editorAdvanced').open = false;
  originalDraft = draft();
  showMain('editorView');
  $('title').focus();
}

function closeEditor() {
  if (!leaveDraft()) return;
  editing = null;
  showMain(current ? 'documentView' : 'welcome');
}

function parseField(id, fallback) {
  try {
    return JSON.parse($(id).value.trim() || fallback);
  } catch {
    $('editorAdvanced').open = true;
    $(id).focus();
    throw new Error(id === 'metadata' ? 'Metadaten müssen gültiges JSON sein.' : 'Quellen müssen eine gültige JSON-Liste sein.');
  }
}

$('newDocument').onclick = handle(() => openEditor(null));
$('editDocument').onclick = handle(() => openEditor(current));
$('cancelEditor').onclick = handle(closeEditor);
$('editorForm').onsubmit = handle(async () => {
  const submittedDraft = draft();
  const [kind, schema_version] = JSON.parse($('kind').value);
  const data = {
    kind, schema_version, title: $('title').value.trim(), content: $('content').value,
    sensitivity: $('sensitivity').value, metadata: parseField('metadata', 'null'), evidence: parseField('evidence', '[]'),
    valid_from: $('validFrom').value.trim() || null, valid_until: $('validUntil').value.trim() || null,
  };
  if (!data.title) throw new Error('Gib einen Titel ein.');
  const saved = editing
    ? await api(objectPath(editing), 'PUT', { expected_revision: editing.revision, data })
    : await api('/objects', 'POST', data);
  const savedObject = asObject(saved);
  if (submittedDraft !== draft()) {
    showDocument(savedObject);
    editing = savedObject;
    originalDraft = submittedDraft;
    $('editorTitle').textContent = 'Objekt bearbeiten';
    showMain('editorView');
    await afterMutation('Objekt gespeichert. Weitere Änderungen sind noch im Editor.', () => loadCollection('library'));
    return;
  }
  editing = null;
  showDocument(savedObject);
  await afterMutation('Objekt gespeichert.', () => loadCollection('library'));
});

$('importDocument').onclick = handle(() => {
  if (!leaveDraft()) return;
  pendingImport = null;
  $('importForm').reset();
  $('importPreview').hidden = true;
  showMain('importView');
});
$('cancelImport').onclick = handle(() => {
  pendingImport = null;
  showMain(current ? 'documentView' : 'welcome');
});
function invalidateImport() {
  pendingImport = null;
  $('importPreview').hidden = true;
}
$('importFile').onchange = invalidateImport;
$('importSensitivity').onchange = invalidateImport;
$('importForm').onsubmit = handle(async () => {
  invalidateImport();
  const file = $('importFile').files[0];
  if (!file || file.size > 262144) throw new Error('Wähle eine UTF-8-Textdatei bis 256 KiB.');
  const mediaType = { txt: 'text/plain', md: 'text/markdown', markdown: 'text/markdown', csv: 'text/csv', json: 'application/json' }[file.name.split('.').at(-1).toLowerCase()];
  if (!mediaType) throw new Error('Dieses Dateiformat wird nicht unterstützt.');
  let text;
  try { text = new TextDecoder('utf-8', { fatal: true }).decode(await file.arrayBuffer()); }
  catch { throw new Error('Die Datei muss UTF-8-kodiert sein.'); }
  const input = { name: file.name, media_type: mediaType, text, sensitivity: $('importSensitivity').value };
  const preview = await api('/import/preview', 'POST', input);
  if (file !== $('importFile').files[0] || input.sensitivity !== $('importSensitivity').value) return;
  pendingImport = input;
  $('importTitle').textContent = preview.title;
  $('importContent').textContent = preview.content;
  $('importPreview').hidden = false;
});
$('commitImport').onclick = handle(async () => {
  if (!pendingImport) return;
  const saved = await api('/import', 'POST', pendingImport);
  pendingImport = null;
  $('importForm').reset();
  $('importContent').textContent = '';
  showDocument(asObject(saved));
  await afterMutation('Datei importiert.', () => loadCollection('library'));
});

$('refreshDocument').onclick = handle(async () => {
  const view = await api(objectPath(current));
  showDocument(asObject(view), panel);
});
$('exportDocument').onclick = handle(() => {
  const { visibility, id, revision, kind, schema_version, title, content, metadata, sensitivity, evidence, valid_from, valid_until } = current;
  const data = visibility === 'raw'
    ? { format: 'aks-object-v1', object: { kind, schema_version, title, content, metadata, sensitivity, evidence, valid_from, valid_until } }
    : { visibility, id, revision, title, summary: content };
  const file = new Blob([JSON.stringify(data, null, 2) + '\n'], { type: 'application/json' });
  const url = URL.createObjectURL(file);
  const link = document.createElement('a');
  link.href = url;
  link.download = `aks-${id}.json`;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
  status('JSON-Export erstellt.');
});
$('archiveDocument').onclick = handle(async () => {
  if (!window.confirm(`„${current.title}“ archivieren? Eine bestehende Freigabe wird dadurch widerrufen.`)) return;
  await api(`${objectPath(current)}/archive`, 'POST', { expected_revision: current.revision });
  current = null;
  showMain('welcome');
  await afterMutation('Objekt archiviert.', () => loadCollection('archive'));
});

async function restore(fromRevision) {
  if (!window.confirm(`„${current.title}“ aus Revision ${fromRevision} wiederherstellen?`)) return;
  const restored = await api(`${objectPath(current)}/restore`, 'POST', {
    expected_revision: current.revision, from_revision: fromRevision,
  });
  showDocument(asObject(restored));
  await afterMutation('Als neue Revision wiederhergestellt.', () => loadCollection('library'));
}
$('restoreDocument').onclick = handle(() => restore(current.revision));
$('restoreRevision').onclick = handle(() => restore(selectedRevision));

for (const [name, tab] of Object.entries(panels)) $(tab).onclick = handle(() => selectPanel(name));

async function loadGraph() {
  const data = await api('/graph', 'POST', { root: current.id, depth: 2, limit: 50 });
  graphObjects = data.nodes.map(asObject);
  const nodes = new Map(graphObjects.map(node => [node.id, node]));
  const display = $('graphResults');
  display.replaceChildren();
  if (!data.edges.length) {
    appendText(display, 'p', 'Keine sichtbaren ausgehenden Beziehungen.', 'muted');
  } else {
    const shortcuts = appendText(display, 'ul', '', 'graph-nodes');
    shortcuts.setAttribute('aria-label', 'Graphknoten');
    for (const node of graphObjects) {
      const item = appendText(shortcuts, 'li', '');
      if (node.id === current.id) appendText(item, 'span', node.title, 'muted');
      else item.append(button(node.title, () => openObject(node.id)));
    }
    const edges = appendText(display, 'ul', '', 'graph-edges');
    edges.setAttribute('aria-label', 'Graphkanten');
    for (const edge of data.edges) {
      const row = appendText(edges, 'li', '');
      appendText(row, 'span', `${nodes.get(edge.source)?.title || edge.source} → ${edge.kind} →`);
      row.append(button(nodes.get(edge.target)?.title || edge.target, () => openObject(edge.target)));
      if (canManage() && edge.source === current.id) {
        row.append(button('Entfernen', async () => {
          if (!window.confirm('Diese Beziehung entfernen?')) return;
          const revision = await api(`${objectPath(current)}/relations/${edge.id}`, 'DELETE', { expected_revision: current.revision });
          updateRevision(revision);
          await afterMutation('Beziehung entfernt.', loadGraph);
        }, { label: `Beziehung ${edge.kind} entfernen`, className: 'quiet-danger' }));
      }
    }
  }
  if (data.truncated) appendText(display, 'p', 'Ein Ausschnitt des Graphen wird angezeigt.', 'muted');
  refreshTargets();
}
$('loadGraph').onclick = handle(loadGraph);
$('relationForm').onsubmit = handle(async () => {
  await api(`${objectPath(current)}/relations`, 'POST', {
    expected_revision: current.revision,
    target: $('relationTarget').value.trim(), kind: $('relationKind').value.trim(),
  });
  updateRevision(current.revision + 1);
  $('relationTarget').value = '';
  await afterMutation('Beziehung angelegt.', loadGraph);
});

async function showRevision(revision) {
  const snapshot = await api(`${objectPath(current)}/history/${revision}`);
  selectedRevision = revision;
  $('revisionTitle').textContent = `${snapshot.object.title} · Revision ${revision}`;
  $('revisionContent').textContent = snapshot.object.content || 'Kein Inhalt';
  $('revisionPreview').hidden = false;
  $('restoreRevision').disabled = revision === current.revision && !current.archived;
}

async function loadHistory(before = null) {
  const query = `limit=${PAGE_SIZE + 1}${before ? `&before=${before}` : ''}`;
  const revisions = await api(`${objectPath(current)}/revisions?${query}`);
  const list = $('historyResults');
  if (!before) {
    list.replaceChildren();
    $('revisionPreview').hidden = true;
  }
  for (const item of revisions.slice(0, PAGE_SIZE)) {
    const row = appendText(list, 'li', '');
    const label = [`Revision ${item.revision}`, date(item.updated_at), item.archived ? 'Archiviert' : ''].filter(Boolean).join(' · ');
    row.append(button(label, () => showRevision(item.revision)));
  }
  historyCursor = revisions.length > PAGE_SIZE ? revisions[PAGE_SIZE - 1].revision : null;
  $('olderHistory').hidden = !historyCursor;
}
$('loadHistory').onclick = handle(() => loadHistory());
$('olderHistory').onclick = handle(() => loadHistory(historyCursor));

$('loadRelease').onclick = handle(async () => {
  const projection = await api(`${objectPath(current)}/projection`);
  if (projection && projection.source_revision !== current.revision) {
    throw new Error('Das Objekt wurde inzwischen geändert. Lade die aktuelle Revision.');
  }
  $('projectionTitle').value = projection?.title ?? '';
  $('projectionSummary').value = projection?.summary ?? '';
  $('releaseState').textContent = projection
    ? `Aktuelle Freigabe-ID ${projection.release.id}`
    : 'Dieses Objekt hat noch keine Freigabe.';
});
$('projectionForm').onsubmit = handle(async () => {
  const projection = await api(`${objectPath(current)}/projection`, 'PUT', {
    expected_revision: current.revision, title: $('projectionTitle').value.trim(), summary: $('projectionSummary').value.trim(),
  });
  updateRevision(projection.source_revision);
  $('releaseState').textContent = `Aktuelle Freigabe-ID ${projection.release.id}`;
  status('Projektion freigegeben.');
});
$('revoke').onclick = handle(async () => {
  if (!window.confirm('Die aktuelle Freigabe widerrufen?')) return;
  const revision = await api(`${objectPath(current)}/projection`, 'DELETE', { expected_revision: current.revision });
  updateRevision(revision);
  $('projectionForm').reset();
  $('releaseState').textContent = 'Freigabe entzogen.';
  status('Freigabe entzogen.');
});

$('moveForm').onsubmit = handle(async event => {
  const dry_run = event.submitter?.value !== 'commit';
  const result = await api(`${objectPath(current)}/move`, 'POST', {
    expected_revision: current.revision, target_id: $('semanticTarget').value.trim(), space_id: $('semanticSpace').value.trim(),
    direction: $('direction').value, strength: Number($('strength').value), dry_run,
  });
  updateRevision(result.revision);
  $('semanticResult').textContent = `${dry_run ? 'Simulation' : 'Angewendet'} · Ähnlichkeit ${result.similarity_before.toFixed(3)} → ${result.similarity_after.toFixed(3)}`;
});
$('reset').onclick = handle(async () => {
  if (!window.confirm('Adaptiven Vektor auf den Basisvektor zurücksetzen?')) return;
  const revision = await api(`${objectPath(current)}/semantic/reset`, 'POST', {
    expected_revision: current.revision, space_id: $('semanticSpace').value.trim(), representation: current.visibility === 'raw' ? 'raw' : 'projection',
  });
  updateRevision(revision);
  $('semanticResult').textContent = 'Basisvektor wiederhergestellt.';
});
