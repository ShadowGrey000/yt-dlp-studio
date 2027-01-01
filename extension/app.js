(() => {
  'use strict';

  const {
    DEFAULT_DOWNLOAD_SETTINGS,
    SPONSOR_CATEGORIES,
    STORAGE_KEY,
    buildPayloadWithCookies,
    exportCookiesForUrls,
    sanitizeDownloadSettings,
    usesExtensionCookies,
  } = StudioShared;
  const SAMPLE_URL = 'https://www.youtube.com/watch?v=aqz-KE-bpKQ';

  const THEMES = [
    { id: 'emerald', name: 'Emerald Dark', sub: 'Default studio', bg: '#0c1017', surface: '#121923', text: '#edf2f8', accent: '#78e1bd' },
    { id: 'midnight', name: 'Midnight Blue', sub: 'Deep slate', bg: '#0a0e1a', surface: '#101729', text: '#ecf2fc', accent: '#60a5fa' },
    { id: 'obsidian', name: 'Obsidian Violet', sub: 'High contrast', bg: '#100e18', surface: '#181423', text: '#f3effa', accent: '#c084fc' },
    { id: 'amber', name: 'Warm Amber', sub: 'Espresso gold', bg: '#110f0d', surface: '#191613', text: '#f7f2ea', accent: '#f5b841' },
    { id: 'light', name: 'Daylight Clean', sub: 'Crisp light', bg: '#f2f5f9', surface: '#ffffff', text: '#131b28', accent: '#0f8a6c' },
  ];

  const VIEW_MODES = [
    { id: 'compact', label: 'Compact' },
    { id: 'list', label: 'List' },
    { id: 'grid', label: 'Grid' },
    { id: 'cards', label: 'Cards' },
  ];

  const DEFAULT_APP_SETTINGS = {
    theme: 'emerald',
    fontSize: 13.0,
    uiScale: 1.0,
    density: 'comfortable',
    viewMode: 'cards',
    maxConcurrent: 2,
    maxConcurrentProcessing: 2,
    autoStartQueue: false,
    autoSwitchToActive: false,
    keepRunningInBackground: true,
    notifications: true,
    speedLimitMb: 0,
    autoRetries: 2,
  };

  const state = {
    tab: 'downloader',
    connected: false,
    managed: false,
    port: 9876,
    key: '',
    manualKey: '',
    clientId: 'ext-' + Math.random().toString(36).slice(2) + Date.now().toString(36),
    prefSeq: 0,
    nativePort: null,
    nativeError: '',
    session: null,
    server: {
      jobs: [],
      queue: [],
      primary: null,
      active_count: 0,
      downloading_count: 0,
      processing_count: 0,
      finished_count: 0,
      queue_count: 0,
      queue_running: false,
      max_concurrent: 2,
      max_concurrent_processing: 2,
    },
    dl: { ...DEFAULT_DOWNLOAD_SETTINGS },
    app: { ...DEFAULT_APP_SETTINGS },
    syncSettings: true,
    seenAppSettingsRev: -1,
    seenPrefsRev: -1,
    seenSyncModeRev: -1,
    prefsDirty: false,
    appSettingsDirty: false,
    urlsText: '',
    recentFolders: [],
    autoCapture: true,
    autoCopyUrl: false,
    advancedOpen: false,
    flagsOpen: false,
    finishedFilter: 'all',
    finishedSearch: '',
    finishedSort: 'newest',
    presets: [],
    expandedLogs: new Set(),
    editingQueueId: null,
    editDraft: null,
    conflictJob: null,
    lastQueueSig: '',
    lastActiveSig: '',
    lastFinishedSig: '',
    pollTimer: null,
    pulseTimer: null,
    savePrefTimer: null,
    toastTimer: null,
    savingAppSettings: false,
    playlist: {
      fetching: false,
      sourceUrl: '',
      title: '',
      uploader: '',
      isPlaylist: false,
      entries: [],
      selected: new Set(),
      filter: '',
      error: '',
      modalOpen: false,
    },
    collapsedPlaylists: new Set(),
  };

  const $ = (id) => document.getElementById(id);

  // ---------- Safe DOM Builders ----------
  function el(tag, attrs, ...children) {
    const node = document.createElement(tag);
    if (attrs) {
      for (const [k, v] of Object.entries(attrs)) {
        if (v === undefined || v === null || v === false) continue;
        if (k === 'className') node.className = v;
        else if (k === 'style' && typeof v === 'object') Object.assign(node.style, v);
        else if (k === 'dataset' && typeof v === 'object') Object.assign(node.dataset, v);
        else if (k.startsWith('on') && typeof v === 'function') node.addEventListener(k.slice(2).toLowerCase(), v);
        else if (k === 'checked' || k === 'disabled' || k === 'hidden' || k === 'value') node[k] = v;
        else node.setAttribute(k, String(v));
      }
    }
    for (const child of children.flat()) {
      if (child === undefined || child === null || child === false) continue;
      if (typeof child === 'string' || typeof child === 'number') {
        node.appendChild(document.createTextNode(String(child)));
      } else {
        node.appendChild(child);
      }
    }
    return node;
  }

  function clearNode(node) {
    while (node.firstChild) node.removeChild(node.firstChild);
  }

  function showToast(message) {
    const box = $('toast');
    const txt = $('toast-text');
    if (!box || !txt) return;
    txt.textContent = message;
    box.hidden = false;
    if (state.toastTimer) clearTimeout(state.toastTimer);
    state.toastTimer = setTimeout(() => {
      box.hidden = true;
    }, 3600);
  }

  // ---------- Storage Helpers ----------
  function storageGet() {
    return new Promise((resolve) => {
      try {
        if (typeof chrome !== 'undefined' && chrome.storage && chrome.storage.local) {
          chrome.storage.local.get(STORAGE_KEY, (res) => {
            if (chrome.runtime && chrome.runtime.lastError) {
              resolve({});
              return;
            }
            resolve((res && res[STORAGE_KEY]) || {});
          });
          return;
        }
      } catch (_) {}
      try {
        const raw = localStorage.getItem(STORAGE_KEY);
        resolve(raw ? JSON.parse(raw) : {});
      } catch (_) {
        resolve({});
      }
    });
  }

  function storageSet(patch) {
    return storageGet().then((prev) => {
      const next = { ...prev, ...patch };
      return new Promise((resolve) => {
        try {
          if (typeof chrome !== 'undefined' && chrome.storage && chrome.storage.local) {
            chrome.storage.local.set({ [STORAGE_KEY]: next }, () => {
              if (chrome.runtime) void chrome.runtime.lastError;
              resolve();
            });
            return;
          }
        } catch (_) {}
        try {
          localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
        } catch (_) {}
        resolve();
      });
    });
  }

  function persistLocalSnapshot() {
    storageSet({
      dl: state.dl,
      app: state.app,
      syncSettings: state.syncSettings,
      urlsText: state.urlsText,
      recentFolders: state.recentFolders,
      finishedFilter: state.finishedFilter,
      autoCapture: state.autoCapture,
      autoCopyUrl: state.autoCopyUrl,
      advancedOpen: state.advancedOpen,
      manualKey: state.manualKey,
      port: state.port,
    });
  }

  function flushPendingSettingsOnClose() {
    persistLocalSnapshot();
    if (!state.connected) return;
    if (state.savePrefTimer) {
      clearTimeout(state.savePrefTimer);
      state.savePrefTimer = null;
    }
    if (state.prefsDirty) {
      state.prefsDirty = false;
      state.prefSeq += 1;
      apiRequest(
        'POST',
        '/preferences?scope=extension',
        {
          settings: state.dl,
          urls: state.urlsText,
          recent: state.recentFolders,
          ui: { advancedOpen: state.advancedOpen },
          client: state.clientId,
          sequence: state.prefSeq,
        },
        { keepalive: true }
      ).catch(() => {});
    }
    if (state.appSettingsDirty) {
      state.appSettingsDirty = false;
      apiRequest('POST', '/app-settings?scope=extension', state.app, { keepalive: true }).catch(() => {});
    }
  }

  // ---------- API & Native Messaging ----------
  function apiRequest(method, path, body, opts) {
    return StudioShared.apiRequest({ key: state.key, port: state.port }, method, path, body, opts);
  }

  async function connectNativeHost() {
    const res = await StudioShared.connectNativeHost();
    state.nativeError = res.error || '';
    if (!res.key) return null;
    state.nativePort = res.nativePort;
    res.nativePort.onDisconnect.addListener(() => {
      state.nativePort = null;
    });
    return res;
  }

  function updateConnectionUi(statusText, online) {
    const pill = $('conn-pill');
    const lbl = $('conn-label');
    if (pill) pill.classList.toggle('online', !!online);
    if (lbl) lbl.textContent = statusText;
  }

  async function establishConnection(explicitKey) {
    updateConnectionUi('Connecting…', false);
    let keyToTry = explicitKey || '';
    let portToTry = state.port || 9876;
    let managed = false;

    if (!keyToTry) {
      let nativeRes = await connectNativeHost();
      if (!nativeRes || !nativeRes.key) {
        // Brief retry in case the background service was finishing shutdown or cold-starting.
        await new Promise((r) => setTimeout(r, 500));
        nativeRes = await connectNativeHost();
      }
      if (nativeRes && nativeRes.key) {
        keyToTry = nativeRes.key;
        portToTry = nativeRes.port;
        managed = true;
      } else if (state.manualKey) {
        keyToTry = state.manualKey;
      }
    }

    if (!keyToTry) {
      state.connected = false;
      updateConnectionUi('Desktop offline', false);
      renderSetupTab(
        state.nativeError
          ? `Native host not connected (${state.nativeError}). Open yt-dlp Studio → Setup & Extension → click Connect Extension, or paste a manual key below.`
          : ''
      );
      renderBottomBar();
      return false;
    }

    state.key = keyToTry;
    state.port = portToTry;
    state.managed = managed;

    try {
      const sess = await apiRequest('GET', '/session');
      state.session = sess;
      state.connected = true;
      updateConnectionUi('Ready to download', true);
      startNativePulse();
      await hydrateFromDesktop();
      await pollStateOnce(true);
      scheduleNextPoll();
      renderSetupTab();
      return true;
    } catch (err) {
      state.connected = false;
      updateConnectionUi(err.status === 401 ? 'Invalid key' : 'Desktop offline', false);
      renderSetupTab(err.message);
      renderBottomBar();
      return false;
    }
  }

  function startNativePulse() {
    if (state.pulseTimer) clearInterval(state.pulseTimer);
    const sendPulse = () => {
      if (!state.connected) return;
      apiRequest('POST', '/native/pulse', { client: state.clientId }).catch(() => {});
    };
    sendPulse();
    state.pulseTimer = setInterval(sendPulse, 10000);
  }

  async function hydrateFromDesktop(overwriteUrls = false) {
    try {
      const remoteApp = await apiRequest('GET', '/app-settings?scope=extension');
      if (typeof remoteApp.syncSettings === 'boolean') {
        state.syncSettings = remoteApp.syncSettings;
      }
      applyAppSettings(remoteApp, false);
    } catch (_) {}

    try {
      const prefs = await apiRequest('GET', '/preferences?scope=extension');
      if (prefs && prefs.settings && typeof prefs.settings === 'object') {
        state.dl = sanitizeDownloadSettings({ ...state.dl, ...prefs.settings });
      }
      if (Array.isArray(prefs.recent) && prefs.recent.length > 0) {
        state.recentFolders = prefs.recent.slice(0, 5);
      }
      if (prefs.ui && typeof prefs.ui.advancedOpen === 'boolean') {
        state.advancedOpen = prefs.ui.advancedOpen;
      }
      if ((overwriteUrls || !state.urlsText.trim()) && typeof prefs.urls === 'string' && prefs.urls.trim()) {
        state.urlsText = prefs.urls;
      }
      syncDownloaderControlsFromState();
      renderCommandPreview();
      persistLocalSnapshot();
    } catch (_) {}

    try {
      state.presets = (await apiRequest('GET', '/presets')).presets;
      renderUserPresets();
    } catch (_) {}
  }

  function scheduleSavePreferences() {
    state.prefsDirty = true;
    persistLocalSnapshot();
    const badge = $('save-state');
    if (badge) badge.textContent = 'Saving…';
    if (state.savePrefTimer) clearTimeout(state.savePrefTimer);
    state.savePrefTimer = setTimeout(async () => {
      state.savePrefTimer = null;
      if (badge) badge.textContent = 'Saved';
      if (!state.connected) return;
      state.prefsDirty = false;
      state.prefSeq += 1;
      try {
        await apiRequest('POST', '/preferences?scope=extension', {
          settings: state.dl,
          urls: state.urlsText,
          recent: state.recentFolders,
          ui: { advancedOpen: state.advancedOpen },
          client: state.clientId,
          sequence: state.prefSeq,
        });
      } catch (_) {}
    }, 250);
  }

  // ---------- App Settings (Live Sync) ----------
  function sanitizeAppSettings(raw) {
    const out = { ...DEFAULT_APP_SETTINGS, ...(raw || {}) };
    if (!THEMES.some((t) => t.id === out.theme)) out.theme = 'emerald';
    out.fontSize = Math.min(17, Math.max(10.5, Number(out.fontSize) || 13));
    out.uiScale = Math.min(1.2, Math.max(0.85, Number(out.uiScale) || 1.0));
    if (!['compact', 'comfortable', 'spacious'].includes(out.density)) out.density = 'comfortable';
    if (!['cards', 'grid', 'list', 'compact'].includes(out.viewMode)) out.viewMode = 'cards';
    out.maxConcurrent = Math.min(32, Math.max(1, Math.round(Number(out.maxConcurrent) || 2)));
    out.maxConcurrentProcessing = Math.min(16, Math.max(1, Math.round(Number(out.maxConcurrentProcessing) || 2)));
    out.autoSwitchToActive = !!out.autoSwitchToActive;
    out.keepRunningInBackground = out.keepRunningInBackground !== false;
    out.notifications = out.notifications !== false;
    out.speedLimitMb = Math.min(1000, Math.max(0, Number(out.speedLimitMb) || 0));
    const retries = Math.round(Number(out.autoRetries));
    out.autoRetries = Number.isFinite(retries) ? Math.min(5, Math.max(0, retries)) : DEFAULT_APP_SETTINGS.autoRetries;
    return out;
  }

  function applyAppSettings(nextRaw, pushToServer = true) {
    state.app = sanitizeAppSettings(nextRaw);
    const html = document.documentElement;
    html.setAttribute('data-theme', state.app.theme);
    html.setAttribute('data-density', state.app.density);
    html.style.setProperty('--font-size', `${state.app.fontSize.toFixed(1)}px`);
    html.style.setProperty('--ui-scale', String(state.app.uiScale));

    syncAppSettingsControls();
    renderViewSwitchers();
    state.lastQueueSig = '';
    state.lastActiveSig = '';
    state.lastFinishedSig = '';
    renderQueueTab();
    renderActiveTab();
    renderFinishedTab();
    renderBottomBar();
    renderPlaylistPanel();
    persistLocalSnapshot();

    if (pushToServer && state.connected) {
      state.savingAppSettings = true;
      state.appSettingsDirty = true;
      apiRequest('POST', '/app-settings?scope=extension', state.app)
        .then((saved) => {
          state.savingAppSettings = false;
          state.appSettingsDirty = false;
          if (saved && saved.maxConcurrent) {
            state.server.max_concurrent = saved.maxConcurrent;
            state.server.max_concurrent_processing = saved.maxConcurrentProcessing;
          }
        })
        .catch(() => {
          state.savingAppSettings = false;
        });
    }
  }

  function syncAppSettingsControls() {
    const syncPill = $('sync-mode-pill');
    if (syncPill) {
      syncPill.textContent = state.syncSettings ? 'Synced' : 'Separate';
      syncPill.className = state.syncSettings ? 'pill accent' : 'pill';
    }
    if ($('sync-mode-synced')) $('sync-mode-synced').classList.toggle('active', !!state.syncSettings);
    if ($('sync-mode-separate')) $('sync-mode-separate').classList.toggle('active', !state.syncSettings);

    const themeObj = THEMES.find((t) => t.id === state.app.theme) || THEMES[0];
    if ($('active-theme-pill')) $('active-theme-pill').textContent = themeObj.name;

    document.querySelectorAll('#theme-grid .swatch-card').forEach((card) => {
      card.classList.toggle('active', card.dataset.theme === state.app.theme);
    });

    if ($('set-font-size')) $('set-font-size').value = String(state.app.fontSize);
    if ($('font-size-val')) $('font-size-val').textContent = `${state.app.fontSize.toFixed(1)} px`;
    document.querySelectorAll('#font-presets [data-fs]').forEach((b) => {
      b.classList.toggle('active', Math.abs(Number(b.dataset.fs) - state.app.fontSize) < 0.25);
    });

    if ($('set-ui-scale')) $('set-ui-scale').value = String(state.app.uiScale);
    if ($('ui-scale-val')) $('ui-scale-val').textContent = `${Math.round(state.app.uiScale * 100)}%`;
    document.querySelectorAll('#scale-presets [data-sc]').forEach((b) => {
      b.classList.toggle('active', Math.abs(Number(b.dataset.sc) - state.app.uiScale) < 0.03);
    });

    document.querySelectorAll('#density-presets [data-density]').forEach((b) => {
      b.classList.toggle('active', b.dataset.density === state.app.density);
    });

    if ($('max-dl-pill')) $('max-dl-pill').textContent = `${state.app.maxConcurrent} downloading`;
    if ($('s-dl-num') && document.activeElement !== $('s-dl-num')) $('s-dl-num').value = String(state.app.maxConcurrent);
    if ($('q-dl-num') && document.activeElement !== $('q-dl-num')) $('q-dl-num').value = String(state.app.maxConcurrent);
    document.querySelectorAll('[data-maxdl]').forEach((b) => {
      b.classList.toggle('active', Number(b.dataset.maxdl) === state.app.maxConcurrent);
    });

    if ($('max-pp-pill')) $('max-pp-pill').textContent = `${state.app.maxConcurrentProcessing} processing`;
    if ($('s-pp-num') && document.activeElement !== $('s-pp-num')) $('s-pp-num').value = String(state.app.maxConcurrentProcessing);
    if ($('q-pp-num') && document.activeElement !== $('q-pp-num')) $('q-pp-num').value = String(state.app.maxConcurrentProcessing);
    document.querySelectorAll('[data-maxpp]').forEach((b) => {
      b.classList.toggle('active', Number(b.dataset.maxpp) === state.app.maxConcurrentProcessing);
    });

    if ($('set-auto-switch')) $('set-auto-switch').checked = state.app.autoSwitchToActive;
    if ($('set-keep-bg')) $('set-keep-bg').checked = state.app.keepRunningInBackground;
    if ($('set-notifications')) $('set-notifications').checked = state.app.notifications;
    if ($('set-speed-limit') && document.activeElement !== $('set-speed-limit')) $('set-speed-limit').value = String(state.app.speedLimitMb);
    if ($('set-auto-retries') && document.activeElement !== $('set-auto-retries')) $('set-auto-retries').value = String(state.app.autoRetries);
  }

  function renderViewSwitchers() {
    document.querySelectorAll('.view-switcher').forEach((wrap) => {
      clearNode(wrap);
      for (const vm of VIEW_MODES) {
        const btn = el(
          'button',
          {
            type: 'button',
            className: 'preset-btn' + (state.app.viewMode === vm.id ? ' active' : ''),
            onClick: () => applyAppSettings({ ...state.app, viewMode: vm.id }, true),
          },
          vm.label
        );
        wrap.appendChild(btn);
      }
    });
  }

  function renderThemeGrid() {
    const grid = $('theme-grid');
    if (!grid) return;
    clearNode(grid);
    for (const t of THEMES) {
      const card = el(
        'button',
        {
          type: 'button',
          className: 'swatch-card' + (state.app.theme === t.id ? ' active' : ''),
          dataset: { theme: t.id },
          style: { background: t.surface, color: t.text },
          onClick: () => applyAppSettings({ ...state.app, theme: t.id }, true),
        },
        el(
          'div',
          { className: 'swatch-dots' },
          el('span', { style: { background: t.bg } }),
          el('span', { style: { background: t.accent } }),
          el('span', { style: { background: t.text } })
        ),
        el('strong', null, t.name),
        el('small', null, t.sub)
      );
      grid.appendChild(card);
    }
  }

  // ---------- URL Parsing, Validation & Command Builder ----------
  function parseUrls(rawText) {
    const lines = String(rawText || '')
      .split(/\r?\n/)
      .map((l) => l.trim())
      .filter(Boolean);
    const valid = [];
    const invalid = [];
    const seen = new Set();
    for (const line of lines) {
      let cleaned = line.replace(/^["']|["']$/g, '').trim();
      try {
        const u = new URL(cleaned);
        if ((u.protocol === 'http:' || u.protocol === 'https:') && u.hostname) {
          if (!seen.has(cleaned)) {
            seen.add(cleaned);
            valid.push(cleaned);
          }
        } else {
          invalid.push(line);
        }
      } catch (_) {
        invalid.push(line);
      }
    }
    return { valid, invalid };
  }

  function recognizeUrls(valid) {
    if (!valid.length) return 'Open a video page or paste a link to get started.';
    if (valid.length === 1) {
      try {
        const u = new URL(valid[0]);
        const host = u.hostname.replace(/^www\./, '');
        if (host.includes('youtube.com') || host === 'youtu.be') {
          if (u.searchParams.get('list')) return `YouTube video in playlist detected (${host})`;
          if (u.pathname.startsWith('/shorts/')) return `YouTube Shorts link detected (${host})`;
          return `YouTube video detected (${host})`;
        }
        return `Media link recognized from ${host}`;
      } catch (_) {
        return '1 link ready';
      }
    }
    return `${valid.length} links ready — Start Download or Add to Queue to process one by one.`;
  }

  function stripOuterQuotes(v) {
    const t = String(v || '').trim();
    if (t.length >= 2 && ((t[0] === '"' && t[t.length - 1] === '"') || (t[0] === "'" && t[t.length - 1] === "'"))) {
      return t.slice(1, -1);
    }
    return t;
  }

  function normalizeDir(raw) {
    const v = stripOuterQuotes(raw);
    if (!v) return { ok: true, value: '' };
    if (/^[a-zA-Z]:[\\/]+$/.test(v)) return { ok: true, value: v[0].toUpperCase() + ':/' };
    const trimmed = v.length > 1 ? v.replace(/[\\/]+$/, '') : v;
    if (trimmed.includes('"') || /^[a-zA-Z]:$/.test(trimmed) || (/^[a-zA-Z]:/.test(trimmed) && !/^[a-zA-Z]:[\\/]/.test(trimmed))) {
      return { ok: false, error: 'Enter a valid folder path (Windows drive paths need a slash after :).' };
    }
    return { ok: true, value: trimmed };
  }

  function isValidTimestamp(v) {
    if (!v) return true;
    return /^(?:\d+(?:\.\d+)?|\d+:\d{1,2}(?::\d{1,2})?(?:\.\d+)?)$/.test(v.trim());
  }

  function quotePs(arg) {
    if (/^[A-Za-z0-9._:/\\-]+$/.test(arg) && !arg.startsWith('-')) return arg;
    return "'" + arg.replace(/'/g, "''") + "'";
  }

  function quoteCmd(arg) {
    if (/^[A-Za-z0-9._:/\\-]+$/.test(arg) && !arg.startsWith('-')) return arg;
    return '"' + arg.replace(/%/g, '%%').replace(/"/g, '\\"') + '"';
  }

  // Splits on spaces, keeping quoted text together. Returns null if a quote is not closed.
  function splitArgs(text) {
    const tokens = text.match(/(?:[^\s"']|"[^"]*"|'[^']*')+|["']/g) || [];
    if (tokens.some((t) => t === '"' || t === "'")) return null;
    return tokens.map((t) => t.replace(/"([^"]*)"|'([^']*)'/g, (_, a, b) => a ?? b));
  }

  function buildCommandPreview(settings, rawUrls) {
    const { valid, invalid } = parseUrls(rawUrls);
    const errors = [];
    const invalidFields = new Set();

    if (invalid.length) {
      errors.push(`Invalid URL(s): ${invalid[0]}`);
      invalidFields.add('urls');
    }

    const dirRes = normalizeDir(settings.directory);
    if (!dirRes.ok) {
      errors.push(dirRes.error);
      invalidFields.add('directory');
    }

    const clipStart = settings.clipStart.trim();
    const clipEnd = settings.clipEnd.trim();
    if (clipStart && !isValidTimestamp(clipStart)) {
      errors.push('Clip start should look like 00:01:30 or 90.');
      invalidFields.add('clipStart');
    }
    if (clipEnd && !isValidTimestamp(clipEnd)) {
      errors.push('Clip end should look like 00:05:00 or 300.');
      invalidFields.add('clipEnd');
    }

    const args = [];
    const breakdown = [];
    const addFlag = (flag, value, desc) => {
      args.push(flag);
      if (value !== null && value !== undefined) args.push(value);
      breakdown.push({ flag, value, desc });
    };

    if (settings.playlistMode === 'no-playlist') addFlag('--no-playlist', null, 'Download only the single video even if part of a playlist');
    else if (settings.playlistMode === 'yes-playlist') addFlag('--yes-playlist', null, 'Download the entire playlist');

    const pItems = settings.playlistItems.trim();
    if (pItems) addFlag('-I', pItems, 'Select specific playlist items');

    if (settings.downloadMode === 'audio-only') {
      addFlag('-x', null, 'Extract audio track only');
      if (settings.audioFormat !== 'best') addFlag('--audio-format', settings.audioFormat, `Convert audio to ${settings.audioFormat.toUpperCase()}`);
      if (settings.audioQuality !== 'default' && !['flac', 'wav', 'alac', 'best'].includes(settings.audioFormat)) {
        addFlag('--audio-quality', settings.audioQuality, 'Target audio bitrate / VBR quality');
      }
    } else {
      const h = settings.resolution !== 'best' ? `[height<=${settings.resolution}]` : '';
      let fmt;
      if (settings.downloadMode === 'video-only') {
        fmt = settings.compatible ? `bv*${h}[vcodec^=avc1]/bv*${h}` : `bv*${h}/b${h}`;
      } else if (settings.compatible) {
        fmt = `bv*${h}[vcodec^=avc1]+ba[acodec^=mp4a]/b${h}[ext=mp4]/bv*${h}+ba/b${h}`;
      } else {
        fmt = `bv*${h}+ba/b${h}`;
      }
      addFlag('-f', fmt, `Select ${settings.downloadMode === 'video-only' ? 'video-only' : 'best video + audio'} stream`);
      if (settings.videoContainer !== 'default') {
        addFlag('--merge-output-format', settings.videoContainer, `Container format: ${settings.videoContainer.toUpperCase()}`);
      }
    }

    if (dirRes.ok && dirRes.value) addFlag('-P', dirRes.value, 'Destination folder');
    const tpl = settings.outputTemplate.trim();
    if (tpl) addFlag('-o', tpl, 'Custom output filename template');

    if (settings.thumbnail) addFlag('--embed-thumbnail', null, 'Embed cover art / thumbnail');
    if (settings.metadata) addFlag('--embed-metadata', null, 'Embed title, uploader & tags');
    if (settings.chapters) addFlag('--embed-chapters', null, 'Embed chapter markers');
    if (settings.subtitles) {
      addFlag('--embed-subs', null, 'Download and embed subtitles');
      if (settings.subtitleLang.trim()) addFlag('--sub-langs', settings.subtitleLang.trim(), 'Subtitle language filter');
    }
    if (settings.sponsorblock) addFlag('--sponsorblock-remove', settings.sponsorCategories, 'Remove these kinds of segments, as marked by SponsorBlock users');
    if (settings.splitChapters) addFlag('--split-chapters', null, 'Also save every chapter as its own file');
    if (clipStart || clipEnd) {
      addFlag('--download-sections', `*${clipStart || '0'}-${clipEnd || 'inf'}`, 'Download only the selected time range');
      addFlag('--force-keyframes-at-cuts', null, 'Ensure frame-accurate clip cuts');
    }
    if (settings.cookiesBrowser === 'extension') {
      addFlag('--cookies', '<extension-session-cookies.txt>', 'Forward live browser cookies via the Chrome/Edge extension (works while open)');
    } else if (settings.cookiesBrowser !== 'none') {
      addFlag('--cookies-from-browser', settings.cookiesBrowser, `Authenticate using ${settings.cookiesBrowser} cookies`);
    }
    if (settings.skipDownloaded && !clipStart && !clipEnd) {
      const list = settings.downloadMode === 'audio-only' ? 'downloaded-audio.txt' : 'downloaded-video.txt';
      addFlag('--download-archive', list, 'Skip anything you already downloaded, and remember what gets downloaded now');
    }
    if (settings.youtubeSupport) {
      addFlag('--remote-components', 'ejs:github', 'Enable YouTube JS challenge solver');
    }

    const extra = splitArgs(settings.extraArgs);
    if (!extra) {
      errors.push('Extra options: a quote is not closed.');
      invalidFields.add('extraArgs');
    } else if (extra.length) {
      args.push(...extra);
      breakdown.push({ flag: extra.join(' '), value: null, desc: 'Your extra options' });
    }

    const prefix = settings.execMode === 'python' ? ['python', '-m', 'yt_dlp'] : ['yt-dlp'];
    const urlTargets = valid.length ? valid : ['<URL>'];
    const allTokens = [...prefix, ...args, ...urlTargets];
    const quoter = settings.shell === 'cmd' ? quoteCmd : quotePs;
    const commandText = allTokens.map((tok, idx) => (idx < prefix.length ? tok : quoter(tok))).join(' ');

    return { valid, invalid, errors, invalidFields, breakdown, commandText, normalizedDir: dirRes.ok ? dirRes.value : '' };
  }

  // ---------- Downloader Tab Sync ----------
  function renderSponsorCategories() {
    const box = $('sponsor-categories');
    if (!box) return;
    clearNode(box);
    box.hidden = !state.dl.sponsorblock;
    const chosen = state.dl.sponsorCategories.split(',');
    for (const [id, label] of SPONSOR_CATEGORIES) {
      const on = chosen.includes(id);
      const input = el('input', {
        type: 'checkbox',
        checked: on,
        disabled: on && chosen.length === 1,
        onChange: () => {
          const next = on ? chosen.filter((c) => c !== id) : [...chosen, id];
          state.dl = sanitizeDownloadSettings({ ...state.dl, sponsorCategories: next.join(',') });
          renderSponsorCategories();
          renderCommandPreview();
          scheduleSavePreferences();
        },
      });
      box.appendChild(el('label', { className: 'check-row' }, input, el('span', null, label)));
    }
  }

  function syncDownloaderControlsFromState() {
    const s = state.dl;
    if ($('urls') && document.activeElement !== $('urls')) $('urls').value = state.urlsText;
    if ($('autoCapture')) $('autoCapture').checked = state.autoCapture;
    if ($('autoCopyUrl')) $('autoCopyUrl').checked = state.autoCopyUrl;
    if ($('playlistMode')) $('playlistMode').value = s.playlistMode;
    if ($('playlistItems')) $('playlistItems').value = s.playlistItems;
    if ($('resolution')) $('resolution').value = s.resolution;
    if ($('videoContainer')) $('videoContainer').value = s.videoContainer;
    if ($('compatible')) $('compatible').checked = s.compatible;
    if ($('audioFormat')) $('audioFormat').value = s.audioFormat;
    if ($('audioQuality')) $('audioQuality').value = s.audioQuality;
    if ($('directory')) $('directory').value = s.directory;
    if ($('outputTemplate')) $('outputTemplate').value = s.outputTemplate;
    if ($('shell')) $('shell').value = s.shell;
    if ($('execMode')) $('execMode').value = s.execMode;
    if ($('thumbnail')) $('thumbnail').checked = s.thumbnail;
    if ($('metadata')) $('metadata').checked = s.metadata;
    if ($('chapters')) $('chapters').checked = s.chapters;
    if ($('subtitles')) $('subtitles').checked = s.subtitles;
    if ($('sponsorblock')) $('sponsorblock').checked = s.sponsorblock;
    renderSponsorCategories();
    if ($('splitChapters')) $('splitChapters').checked = s.splitChapters;
    if ($('skipDownloaded')) $('skipDownloaded').checked = s.skipDownloaded;
    if ($('extraArgs') && document.activeElement !== $('extraArgs')) $('extraArgs').value = s.extraArgs;
    if ($('subtitleLang')) $('subtitleLang').value = s.subtitleLang;
    if ($('clipStart')) $('clipStart').value = s.clipStart;
    if ($('clipEnd')) $('clipEnd').value = s.clipEnd;
    if ($('cookiesBrowser')) $('cookiesBrowser').value = s.cookiesBrowser;
    if ($('youtubeSupport')) $('youtubeSupport').checked = s.youtubeSupport;

    document.querySelectorAll('#mode-grid .mode-card').forEach((btn) => {
      btn.classList.toggle('active', btn.dataset.mode === s.downloadMode);
    });
    if ($('video-fields')) $('video-fields').hidden = s.downloadMode === 'audio-only';
    if ($('audio-fields')) $('audio-fields').hidden = s.downloadMode !== 'audio-only';
    if ($('audioQuality')) {
      $('audioQuality').disabled = ['flac', 'wav', 'alac', 'best'].includes(s.audioFormat);
    }

    if ($('advanced-body')) $('advanced-body').hidden = !state.advancedOpen;
    if ($('advanced-caret')) $('advanced-caret').textContent = state.advancedOpen ? '▾' : '▸';
    if ($('flag-list')) $('flag-list').hidden = !state.flagsOpen;
    if ($('flags-caret')) $('flags-caret').textContent = (state.flagsOpen ? '▾ ' : '▸ ') + 'What’s in this command';

    renderRecentFolders();
  }

  function renderRecentFolders() {
    const wrap = $('recent-folders');
    if (!wrap) return;
    clearNode(wrap);
    for (const folder of state.recentFolders.slice(0, 5)) {
      const parts = folder.split(/[\\/]/).filter(Boolean);
      const label = parts.length ? parts[parts.length - 1] : folder;
      wrap.appendChild(
        el(
          'button',
          {
            type: 'button',
            className: 'preset-btn' + (state.dl.directory === folder ? ' active' : ''),
            title: folder,
            onClick: () => {
              state.dl.directory = folder;
              $('directory').value = folder;
              renderCommandPreview();
              renderRecentFolders();
              scheduleSavePreferences();
            },
          },
          label
        )
      );
    }
  }

  function rememberFolder(folder) {
    const clean = stripOuterQuotes(folder);
    if (!clean) return;
    state.recentFolders = [clean, ...state.recentFolders.filter((f) => f !== clean)].slice(0, 5);
    renderRecentFolders();
  }

  function isLikelyPlaylistUrl(rawUrl) {
    try {
      const u = new URL(String(rawUrl || '').trim());
      if (u.searchParams.get('list')) return true;
      const p = u.pathname.toLowerCase();
      return (
        p.includes('/playlist') ||
        p.includes('/sets/') ||
        p.includes('/album/') ||
        p.includes('/albums/') ||
        p.includes('/showcase/')
      );
    } catch (_) {
      return false;
    }
  }

  function clearPlaylistState() {
    state.playlist.fetching = false;
    state.playlist.sourceUrl = '';
    state.playlist.title = '';
    state.playlist.uploader = '';
    state.playlist.isPlaylist = false;
    state.playlist.entries = [];
    state.playlist.selected = new Set();
    state.playlist.filter = '';
    state.playlist.error = '';
    if ($('playlist-filter')) $('playlist-filter').value = '';
  }

  function hasActivePlaylist(prev) {
    return (
      state.playlist.entries.length > 0 &&
      !!state.playlist.sourceUrl &&
      prev.valid.length === 1 &&
      prev.valid[0] === state.playlist.sourceUrl
    );
  }

  function shouldAutoExpandPlaylist(prev) {
    if (prev.valid.length !== 1) return false;
    return (
      state.dl.playlistMode === 'yes-playlist' ||
      (state.dl.playlistMode === 'default' && isLikelyPlaylistUrl(prev.valid[0]))
    );
  }

  function getSelectedPlaylistEntries() {
    return state.playlist.entries.filter((_, idx) => state.playlist.selected.has(idx));
  }

  function renderPlaylistPanel(prevOpt) {
    const prev = prevOpt || buildCommandPreview(state.dl, state.urlsText);
    const pl = state.playlist;
    const active = hasActivePlaylist(prev);
    const singleUrl = prev.valid.length === 1 ? prev.valid[0] : '';
    const isPlUrl = !!singleUrl && isLikelyPlaylistUrl(singleUrl);

    const fetchBtn = $('fetch-playlist-btn');
    if (fetchBtn) {
      fetchBtn.disabled = !state.connected || !singleUrl || prev.errors.length > 0 || pl.fetching;
      fetchBtn.textContent = pl.fetching
        ? 'Fetching playlist…'
        : active
          ? 'Refresh playlist'
          : 'Fetch playlist items';
    }

    const note = $('playlist-status-note');
    if (note) {
      if (pl.fetching) {
        note.textContent = 'Reading playlist entries from yt-dlp…';
      } else if (isPlUrl && !active) {
        note.textContent = 'Playlist detected — fetch to list all items and download/process in parallel.';
      } else {
        note.textContent = 'Lists all videos or audios to download & process in parallel.';
      }
    }

    const errBox = $('playlist-error');
    if (errBox) {
      if (pl.error) {
        errBox.textContent = pl.error;
        errBox.hidden = false;
      } else {
        errBox.hidden = true;
      }
    }

    const panel = $('playlist-panel');
    if (!panel) return;
    if (!active) {
      panel.hidden = true;
      return;
    }
    panel.hidden = false;

    const total = pl.entries.length;
    const selCount = pl.selected.size;
    const isAudio = state.dl.downloadMode === 'audio-only';
    const mediaWord = isAudio
      ? total === 1 ? 'audio' : 'audios'
      : total === 1 ? 'video' : 'videos';
    const mediaTag = isAudio ? 'AUDIO' : 'VIDEO';

    if ($('playlist-title')) {
      $('playlist-title').textContent = pl.title || 'Playlist';
      $('playlist-title').title = pl.title || 'Playlist';
    }
    if ($('playlist-uploader')) {
      if (pl.uploader) {
        $('playlist-uploader').textContent = `Channel / uploader: ${pl.uploader}`;
        $('playlist-uploader').hidden = false;
      } else {
        $('playlist-uploader').hidden = true;
      }
    }
    if ($('playlist-count-pill')) {
      $('playlist-count-pill').textContent = `${total} ${mediaWord}`;
    }
    if ($('playlist-selected-pill')) {
      $('playlist-selected-pill').textContent = `${selCount}/${total} selected`;
    }

    const filterInput = $('playlist-filter');
    if (filterInput) {
      filterInput.hidden = total <= 6;
      if (document.activeElement !== filterInput) {
        filterInput.value = pl.filter;
      }
    }

    const list = $('playlist-list');
    if (list) {
      clearNode(list);
      const q = (pl.filter || '').trim().toLowerCase();
      let shown = 0;
      pl.entries.forEach((entry, idx) => {
        if (
          q &&
          !(entry.title || '').toLowerCase().includes(q) &&
          !(entry.uploader || '').toLowerCase().includes(q)
        ) {
          return;
        }
        shown += 1;
        const checked = pl.selected.has(idx);
        const cb = el('input', {
          type: 'checkbox',
          checked,
          onChange: (ev) => {
            if (ev.target.checked) pl.selected.add(idx);
            else pl.selected.delete(idx);
            renderCommandPreview();
          },
        });
        const row = el(
          'label',
          { className: 'playlist-row' + (checked ? ' selected' : '') },
          cb,
          el('span', { className: 'playlist-idx' }, `#${entry.index || idx + 1}`),
          el('span', { className: 'playlist-item-title', title: entry.title || entry.url }, entry.title || entry.url),
          el('span', { className: 'playlist-media-tag' + (isAudio ? ' audio' : '') }, mediaTag),
          el('span', { className: 'playlist-dur' }, entry.duration_label || '—')
        );
        list.appendChild(row);
      });
      if (shown === 0) {
        list.appendChild(el('div', { className: 'muted-note', style: { padding: '6px 2px' } }, 'No playlist items match your filter.'));
      }
    }

    if ($('playlist-foot')) {
      $('playlist-foot').textContent =
        `Pipeline: DL max ${state.app.maxConcurrent} · Processing max ${state.app.maxConcurrentProcessing} — next file starts downloading while previous processes.`;
    }
    if ($('playlist-inline-start')) {
      $('playlist-inline-start').textContent = `Start playlist (${selCount})`;
      $('playlist-inline-start').disabled = !state.connected || selCount === 0 || pl.fetching;
    }
    if ($('playlist-inline-queue')) {
      $('playlist-inline-queue').textContent = `Add ${selCount} to Queue`;
      $('playlist-inline-queue').disabled = !state.connected || selCount === 0 || pl.fetching;
    }
    if (pl.modalOpen) renderPlaylistModal();
  }

  function openPlaylistModal() {
    if (!state.playlist.entries.length) return;
    state.playlist.modalOpen = true;
    renderPlaylistModal();
    if ($('playlist-modal')) $('playlist-modal').hidden = false;
  }

  function closePlaylistModal() {
    state.playlist.modalOpen = false;
    if ($('playlist-modal')) $('playlist-modal').hidden = true;
  }

  function renderPlaylistModal() {
    const modal = $('playlist-modal');
    if (!modal) return;
    const pl = state.playlist;
    if (!pl.modalOpen || !pl.entries.length) {
      modal.hidden = true;
      return;
    }
    modal.hidden = false;
    const total = pl.entries.length;
    const selCount = pl.selected.size;
    const isAudio = state.dl.downloadMode === 'audio-only';
    const mediaWord = isAudio
      ? total === 1 ? 'audio' : 'audios'
      : total === 1 ? 'video' : 'videos';
    const mediaTag = isAudio ? 'AUDIO' : 'VIDEO';

    if ($('pl-modal-title')) {
      $('pl-modal-title').textContent = pl.title || 'Playlist';
      $('pl-modal-title').title = pl.title || 'Playlist';
    }
    if ($('pl-modal-uploader')) {
      if (pl.uploader) {
        $('pl-modal-uploader').textContent = `Channel / uploader: ${pl.uploader}`;
        $('pl-modal-uploader').hidden = false;
      } else {
        $('pl-modal-uploader').hidden = true;
      }
    }
    if ($('pl-modal-count')) $('pl-modal-count').textContent = `${total} ${mediaWord}`;
    if ($('pl-modal-selected')) $('pl-modal-selected').textContent = `${selCount}/${total} selected`;

    const filterInput = $('pl-modal-filter');
    if (filterInput) {
      filterInput.hidden = total <= 6;
      if (document.activeElement !== filterInput) filterInput.value = pl.filter;
    }

    const list = $('pl-modal-list');
    if (list) {
      clearNode(list);
      const q = (pl.filter || '').trim().toLowerCase();
      let shown = 0;
      pl.entries.forEach((entry, idx) => {
        if (
          q &&
          !(entry.title || '').toLowerCase().includes(q) &&
          !(entry.uploader || '').toLowerCase().includes(q)
        ) {
          return;
        }
        shown += 1;
        const checked = pl.selected.has(idx);
        const cb = el('input', {
          type: 'checkbox',
          checked,
          onChange: (ev) => {
            if (ev.target.checked) pl.selected.add(idx);
            else pl.selected.delete(idx);
            renderCommandPreview();
          },
        });
        list.appendChild(
          el(
            'label',
            { className: 'playlist-row' + (checked ? ' selected' : '') },
            cb,
            el('span', { className: 'playlist-idx' }, `#${entry.index || idx + 1}`),
            el('span', { className: 'playlist-item-title', title: entry.title || entry.url }, entry.title || entry.url),
            el('span', { className: 'playlist-media-tag' + (isAudio ? ' audio' : '') }, mediaTag),
            el('span', { className: 'playlist-dur' }, entry.duration_label || '—')
          )
        );
      });
      if (shown === 0) {
        list.appendChild(el('div', { className: 'muted-note', style: { padding: '6px 2px' } }, 'No playlist items match your filter.'));
      }
    }

    if ($('pl-modal-foot')) {
      $('pl-modal-foot').textContent =
        `Pipeline: DL max ${state.app.maxConcurrent} · Processing max ${state.app.maxConcurrentProcessing} — next file downloads while previous processes.`;
    }
    if ($('pl-modal-start')) {
      $('pl-modal-start').textContent = `Start playlist (${selCount})`;
      $('pl-modal-start').disabled = !state.connected || selCount === 0;
    }
    if ($('pl-modal-queue')) {
      $('pl-modal-queue').textContent = `Add ${selCount} to Queue`;
      $('pl-modal-queue').disabled = !state.connected || selCount === 0;
    }
  }

  function renderCommandPreview() {
    const prev = buildCommandPreview(state.dl, state.urlsText);
    if (
      !state.playlist.fetching &&
      state.playlist.sourceUrl &&
      (prev.valid.length !== 1 || prev.valid[0] !== state.playlist.sourceUrl)
    ) {
      clearPlaylistState();
    }

    const activePlaylist = hasActivePlaylist(prev);
    const selectedCount = state.playlist.selected.size;

    if ($('url-count')) {
      $('url-count').textContent = `${prev.valid.length} ${prev.valid.length === 1 ? 'link' : 'links'}`;
    }
    if ($('source-recognition')) {
      $('source-recognition').textContent = recognizeUrls(prev.valid);
    }
    if ($('output-command')) {
      $('output-command').textContent = prev.commandText;
    }
    if ($('start-download-label')) {
      if (state.playlist.fetching) {
        $('start-download-label').textContent = 'Fetching playlist…';
      } else if (activePlaylist) {
        $('start-download-label').textContent = `Start playlist (${selectedCount})`;
      } else {
        $('start-download-label').textContent = 'Start download';
      }
    }
    if ($('add-queue-label')) {
      if (activePlaylist) {
        $('add-queue-label').textContent = `Add ${selectedCount} to Queue`;
      } else {
        $('add-queue-label').textContent = prev.valid.length > 1 ? `Add ${prev.valid.length} to Queue` : 'Add to Queue';
      }
    }

    const vBox = $('validation-box');
    if (vBox) {
      if (prev.errors.length) {
        vBox.textContent = prev.errors.join('\n');
        vBox.hidden = false;
      } else {
        vBox.hidden = true;
      }
    }

    ['urls', 'directory', 'clipStart', 'clipEnd', 'extraArgs'].forEach((id) => {
      const input = $(id);
      if (input) input.classList.toggle('invalid', prev.invalidFields.has(id));
    });

    if ($('flag-count')) {
      $('flag-count').textContent = `${prev.breakdown.length} ${prev.breakdown.length === 1 ? 'option' : 'options'}`;
    }
    const list = $('flag-list');
    if (list) {
      clearNode(list);
      for (const item of prev.breakdown) {
        list.appendChild(
          el(
            'div',
            { className: 'flag-item' },
            el('code', null, item.value ? `${item.flag} ${item.value}` : item.flag),
            el('span', null, item.desc)
          )
        );
      }
    }

    renderPlaylistPanel(prev);

    const canRun =
      state.connected &&
      prev.valid.length > 0 &&
      prev.errors.length === 0 &&
      !state.playlist.fetching &&
      (!activePlaylist || selectedCount > 0);
    if ($('start-download')) $('start-download').disabled = !canRun;
    if ($('add-to-queue')) $('add-to-queue').disabled = !canRun;
    return prev;
  }

  // ---------- The User's Own Presets (shared with the desktop app) ----------
  function renderUserPresets() {
    const row = $('user-preset-row');
    if (!row) return;
    clearNode(row);
    for (const preset of state.presets) {
      row.appendChild(
        el(
          'span',
          { className: 'user-preset' },
          el('button', { type: 'button', className: 'preset-btn', onClick: () => applyUserPreset(preset) }, preset.name),
          el('button', { type: 'button', className: 'link-btn', title: `Delete "${preset.name}"`, 'aria-label': `Delete preset ${preset.name}`, onClick: () => changePresets('/presets/delete', { name: preset.name }, `Deleted "${preset.name}".`) }, '×')
        )
      );
    }
  }

  async function changePresets(path, body, message) {
    try {
      state.presets = (await apiRequest('POST', path, body)).presets;
      renderUserPresets();
      showToast(message);
      return true;
    } catch (e) {
      showToast(e.message);
      return false;
    }
  }

  function applyUserPreset(preset) {
    // These belong to the current link rather than to the preset.
    const { clipStart, clipEnd, playlistItems } = state.dl;
    state.dl = sanitizeDownloadSettings({ ...preset.settings, clipStart, clipEnd, playlistItems });
    syncDownloaderControlsFromState();
    renderCommandPreview();
    scheduleSavePreferences();
    showToast(`Applied "${preset.name}".`);
  }

  function applyPreset(presetId) {
    const s = state.dl;
    s.downloadMode = 'video-audio';
    s.resolution = 'best';
    s.videoContainer = 'default';
    s.compatible = false;
    s.audioFormat = 'mp3';
    s.audioQuality = 'default';
    s.thumbnail = false;
    s.metadata = false;
    s.chapters = false;
    s.subtitles = false;
    s.sponsorblock = false;

    if (presetId === 'mp4') {
      s.videoContainer = 'mp4';
      s.compatible = true;
    } else if (presetId === '4k') {
      s.resolution = '2160';
      s.videoContainer = 'mp4';
    } else if (presetId === 'mp3') {
      s.downloadMode = 'audio-only';
      s.audioQuality = '0';
      s.thumbnail = true;
      s.metadata = true;
    } else if (presetId === '1080') {
      s.resolution = '1080';
      s.videoContainer = 'mp4';
      s.thumbnail = true;
      s.subtitles = true;
    }
    syncDownloaderControlsFromState();
    renderCommandPreview();
    scheduleSavePreferences();
    showToast('Preset applied.');
  }

  // ---------- Active Tab URL Capture ----------
  function captureCurrentTabUrl(explicit = false) {
    if (typeof chrome === 'undefined' || !chrome.tabs || !chrome.tabs.query) return;
    chrome.tabs.query({ active: true, currentWindow: true }, (tabs) => {
      if (chrome.runtime && chrome.runtime.lastError) return;
      const tab = tabs && tabs[0];
      const url = tab && tab.url ? tab.url : '';
      if (!/^https?:\/\//i.test(url)) {
        if (explicit) showToast('Active tab is not an HTTP/HTTPS page.');
        return;
      }
      if (explicit || !state.urlsText.trim()) {
        state.urlsText = url;
        if ($('urls')) $('urls').value = url;
        renderCommandPreview();
        scheduleSavePreferences();
        if (explicit) showToast('Loaded active tab URL.');
        if (state.autoCopyUrl) {
          navigator.clipboard.writeText(url).catch(() => {});
        }
      }
    });
  }

  // ---------- Tab Navigation ----------
  function switchTab(tabName) {
    state.tab = tabName;
    document.querySelectorAll('.nav-tab').forEach((btn) => {
      btn.classList.toggle('active', btn.dataset.tab === tabName);
    });
    ['downloader', 'queue', 'active', 'finished', 'settings', 'setup'].forEach((t) => {
      const sec = $(`tab-${t}`);
      if (sec) sec.hidden = t !== tabName;
    });
    if (tabName === 'queue') renderQueueTab(true);
    if (tabName === 'active') renderActiveTab(true);
    if (tabName === 'finished') renderFinishedTab(true);
    if (tabName === 'setup') renderSetupTab();
  }

  // ---------- Live Polling ----------
  async function pollStateOnce(forceRender = false) {
    if (!state.connected) return;
    try {
      const data = await apiRequest('GET', '/state');
      state.server = data;

      if (typeof data.sync_settings === 'boolean') {
        state.syncSettings = data.sync_settings;
      }

      const syncRev = typeof data.sync_mode_rev === 'number' ? data.sync_mode_rev : -1;
      const appRev = typeof data.app_settings_rev === 'number' ? data.app_settings_rev : -1;
      const prefsRev = typeof data.prefs_rev === 'number' ? data.prefs_rev : -1;

      if (state.seenSyncModeRev === -1) {
        state.seenSyncModeRev = syncRev;
        state.seenAppSettingsRev = appRev;
        state.seenPrefsRev = prefsRev;
        syncAppSettingsControls();
      } else if (syncRev !== state.seenSyncModeRev) {
        state.seenSyncModeRev = syncRev;
        state.seenAppSettingsRev = appRev;
        state.seenPrefsRev = prefsRev;
        await hydrateFromDesktop(false);
      } else if (state.syncSettings && !state.savingAppSettings) {
        if (appRev !== state.seenAppSettingsRev) {
          state.seenAppSettingsRev = appRev;
          try {
            const remoteApp = await apiRequest('GET', '/app-settings?scope=extension');
            applyAppSettings(remoteApp, false);
          } catch (_) {}
        }
        if (prefsRev !== state.seenPrefsRev && !state.prefsDirty) {
          state.seenPrefsRev = prefsRev;
          try {
            const prefs = await apiRequest('GET', '/preferences?scope=extension');
            if (prefs && prefs.settings && typeof prefs.settings === 'object') {
              state.dl = sanitizeDownloadSettings({ ...state.dl, ...prefs.settings });
              if (Array.isArray(prefs.recent)) state.recentFolders = prefs.recent.slice(0, 5);
              if (prefs.ui && typeof prefs.ui.advancedOpen === 'boolean') state.advancedOpen = prefs.ui.advancedOpen;
              syncDownloaderControlsFromState();
              renderCommandPreview();
              persistLocalSnapshot();
            }
          } catch (_) {}
        }
      }

      updateTabBadges();
      renderBottomBar();
      renderCommandPreview();
      renderYtDlpUpdate();
      if (state.tab === 'queue' || forceRender) renderQueueTab(forceRender);
      if (state.tab === 'active' || forceRender) renderActiveTab(forceRender);
      if (state.tab === 'finished' || forceRender) renderFinishedTab(forceRender);
    } catch (err) {
      if (err && err.status === 401) {
        state.connected = false;
        updateConnectionUi('Invalid key', false);
      }
    }
  }

  function scheduleNextPoll() {
    if (state.pollTimer) clearTimeout(state.pollTimer);
    if (!state.connected) return;
    const fast = state.server.active_count > 0 || state.server.queue_running;
    state.pollTimer = setTimeout(async () => {
      await pollStateOnce(false);
      scheduleNextPoll();
    }, fast ? 450 : 2200);
  }

  function updateTabBadges() {
    const setBadge = (id, count) => {
      const b = $(id);
      if (!b) return;
      b.textContent = String(count);
      b.hidden = count <= 0;
    };
    setBadge('badge-queue', state.server.queue_count || 0);
    setBadge('badge-active', state.server.active_count || 0);
    setBadge('badge-finished', state.server.finished_count || 0);
  }

  // ---------- Job Helpers ----------
  function isTerminal(status) {
    return status === 'finished' || status === 'error' || status === 'cancelled';
  }

  function statusColorVar(status) {
    if (status === 'finished') return 'var(--success)';
    if (status === 'error') return 'var(--danger)';
    if (status === 'cancelled' || status === 'cancelling') return 'var(--amber)';
    if (status === 'postprocessing') return 'var(--blue)';
    return 'var(--accent)';
  }

  function statusPillClass(status) {
    if (status === 'finished') return 'pill success';
    if (status === 'error') return 'pill danger';
    if (status === 'cancelled' || status === 'cancelling') return 'pill amber';
    if (status === 'postprocessing') return 'pill blue';
    return 'pill accent';
  }

  function statusLabel(status) {
    if (status === 'finished') return 'FINISHED';
    if (status === 'error') return 'FAILED';
    if (status === 'cancelled') return 'STOPPED';
    if (status === 'cancelling') return 'STOPPING';
    if (status === 'postprocessing') return 'PROCESSING';
    if (status === 'downloading') return 'DOWNLOADING';
    return 'PREPARING';
  }

  function makeProgressBar(job, small = false) {
    const track = el('div', { className: 'prog-track' + (small ? ' sm' : '') });
    const fill = el('div', { className: 'prog-fill' });
    if (job.status === 'finished') {
      fill.classList.add('finished');
      fill.style.width = '100%';
    } else if (job.status === 'error') {
      fill.classList.add('error');
      fill.style.width = `${Math.max(8, Math.min(100, job.percent || 100))}%`;
    } else if (job.status === 'cancelled') {
      fill.classList.add('cancelled');
      fill.style.width = `${Math.max(4, Math.min(100, job.percent || 0))}%`;
    } else {
      if (job.status === 'postprocessing') fill.classList.add('postprocessing');
      if (job.progress_known && typeof job.percent === 'number') {
        fill.classList.add('running');
        fill.style.width = `${Math.max(2, Math.min(100, job.percent))}%`;
      } else {
        fill.classList.add('indeterminate');
      }
    }
    track.appendChild(fill);
    return track;
  }

  function makeStageStepper(job) {
    const names = ['Prepare', 'Download', 'Process', 'Done'];
    let idx = 0;
    if (job.status === 'extracting') idx = 0;
    else if (job.status === 'downloading') idx = 1;
    else if (job.status === 'postprocessing') idx = 2;
    else if (job.status === 'finished') idx = 4;
    else if (job.status === 'error' || job.status === 'cancelled') idx = -1;

    const wrap = el('div', { className: 'stages' });
    names.forEach((name, i) => {
      let cls = 'stage';
      let dotTxt = String(i + 1);
      if (job.status === 'finished') {
        cls += ' complete finished-stage';
        dotTxt = '✓';
      } else if (job.status === 'error' && i === 1) {
        cls += ' failed';
        dotTxt = '!';
      } else if (idx >= 0 && i < idx) {
        cls += ' complete';
        dotTxt = '✓';
      } else if (idx === i) {
        cls += ' current';
      }
      wrap.appendChild(el('div', { className: cls }, el('span', { className: 'stage-dot' }, dotTxt), el('span', null, name)));
    });
    return wrap;
  }

  function percentText(job) {
    if (job.status === 'finished') return '100%';
    if (job.status === 'error') return 'Failed';
    if (job.status === 'cancelled') return 'Stopped';
    if (job.progress_known && typeof job.percent === 'number') return `${job.percent.toFixed(1)}%`;
    return 'Working…';
  }

  // Runs a job again. Null if there is no reason to. Same rules as JobSnapshot::retry_label in src/runner.rs.
  function retryButton(job) {
    const label =
      job.status === 'cancelled' ? 'Resume'
      : job.status === 'error' ? 'Redownload'
      : job.skipped ? 'Download anyway'
      : null;
    return label && el('button', { type: 'button', className: 'btn sm', onClick: () => retryJobWithConflictCheck(job) }, label);
  }

  function errorHint(job) {
    return job.error_hint ? el('div', { className: 'job-hint' }, job.error_hint) : null;
  }

  function formatJobCard(job, isFinishedTab) {
    const logsOpen = state.expandedLogs.has(job.job_id);
    const logsCount = Array.isArray(job.logs) ? job.logs.length : 0;

    const actionNodes = [];
    if (!isFinishedTab) {
      actionNodes.push(
        el(
          'button',
          {
            type: 'button',
            className: 'btn danger sm',
            disabled: job.status === 'cancelling',
            onClick: () => stopJob(job.job_id),
          },
          job.status === 'cancelling' ? 'Stopping…' : 'Stop'
        )
      );
    } else {
      if (job.status === 'finished' && job.output_path) {
        actionNodes.push(el('button', { type: 'button', className: 'btn accent-outline sm', onClick: () => openJobFile(job.job_id) }, 'Open File'));
      }
      actionNodes.push(el('button', { type: 'button', className: 'btn sm', onClick: () => openJobFolder(job.job_id) }, 'Folder'));
      actionNodes.push(retryButton(job));
      actionNodes.push(el('button', { type: 'button', className: 'btn danger sm', onClick: () => deleteJobFile(job.job_id) }, 'Delete File'));
      actionNodes.push(el('button', { type: 'button', className: 'btn quiet sm', onClick: () => dismissJob(job.job_id) }, 'Dismiss'));
    }
    actionNodes.push(el('span', { className: statusPillClass(job.status) }, statusLabel(job.status)));

    const card = el(
      'div',
      {
        className: 'card' + (job.status === 'finished' ? ' finished-border' : !isFinishedTab ? ' accent-border' : ''),
      },
      el(
        'div',
        { className: 'card-head', style: { marginBottom: '6px' } },
        el(
          'div',
          { style: { display: 'flex', alignItems: 'center', gap: '8px', minWidth: 0, flex: 1 } },
          el('span', { className: 'dot', style: { color: statusColorVar(job.status) } }),
          el(
            'div',
            { style: { minWidth: 0, flex: 1 } },
            el('div', { className: 'list-title', title: job.title }, job.title),
            el('div', { className: 'list-sub', title: `${job.format_summary} · ${job.directory || 'App folder'}` }, `${job.format_summary} · ${job.directory || 'App folder'}`)
          )
        ),
        el('div', { className: 'list-right' }, ...actionNodes)
      ),
      el(
        'div',
        { className: 'inline-bar', style: { marginTop: '0', marginBottom: '4px' } },
        el('span', { style: { fontSize: '11px', color: statusColorVar(job.status), fontWeight: '600' } }, job.phase_label || ''),
        el('span', { style: { fontFamily: 'var(--mono)', fontSize: '11px', fontWeight: '700', color: statusColorVar(job.status) } }, percentText(job))
      ),
      errorHint(job),
      makeStageStepper(job),
      makeProgressBar(job),
      el(
        'div',
        { className: 'metrics-4' },
        el('div', { className: 'metric' }, el('span', null, 'Speed'), el('strong', null, job.speed || '—')),
        el('div', { className: 'metric' }, el('span', null, 'Transferred'), el('strong', null, job.size || '—')),
        el('div', { className: 'metric' }, el('span', null, 'Time left'), el('strong', null, job.eta || '—')),
        el('div', { className: 'metric' }, el('span', null, 'Stream / Clip'), el('strong', null, job.clip_duration ? `${job.clip_elapsed || '00:00'} / ${job.clip_duration}` : job.stream_number ? `Stream #${job.stream_number}` : '—'))
      ),
      el('div', { className: 'divider' }),
      el(
        'div',
        { className: 'inline-bar', style: { marginTop: '0' } },
        el(
          'button',
          {
            type: 'button',
            className: 'link-btn',
            style: { color: 'var(--muted)' },
            onClick: () => {
              if (state.expandedLogs.has(job.job_id)) state.expandedLogs.delete(job.job_id);
              else state.expandedLogs.add(job.job_id);
              if (isFinishedTab) renderFinishedTab(true);
              else renderActiveTab(true);
            },
          },
          `${logsOpen ? '▾' : '▸'} Activity log (${logsCount} lines)`
        ),
        el(
          'div',
          { className: 'inline-links' },
          el(
            'button',
            {
              type: 'button',
              className: 'link-btn',
              onClick: () => {
                navigator.clipboard.writeText((job.logs || []).join('\n')).then(() => showToast('Log copied to clipboard.')).catch(() => {});
              },
            },
            'Copy log'
          ),
          el('button', { type: 'button', className: 'link-btn', onClick: () => clearJobLogs(job.job_id) }, 'Clear')
        )
      ),
      logsOpen ? el('pre', { className: 'log-box' }, (job.logs && job.logs.length ? job.logs.join('\n') : 'No log lines yet.')) : null
    );
    return card;
  }

  function formatJobGridCard(job, isFinishedTab) {
    const actions = [];
    if (!isFinishedTab) {
      actions.push(el('button', { type: 'button', className: 'btn danger sm', onClick: () => stopJob(job.job_id) }, 'Stop'));
    } else {
      if (job.status === 'finished' && job.output_path) {
        actions.push(el('button', { type: 'button', className: 'btn accent-outline sm', onClick: () => openJobFile(job.job_id) }, 'Open'));
      }
      actions.push(retryButton(job));
      actions.push(el('button', { type: 'button', className: 'btn danger sm', onClick: () => deleteJobFile(job.job_id) }, 'Delete'));
      actions.push(el('button', { type: 'button', className: 'btn quiet sm', onClick: () => dismissJob(job.job_id) }, '×'));
    }

    return el(
      'div',
      { className: 'card' + (job.status === 'finished' ? ' finished-border' : !isFinishedTab ? ' accent-border' : '') },
      el(
        'div',
        { className: 'inline-bar', style: { marginTop: '0', marginBottom: '5px' } },
        el('span', { className: statusPillClass(job.status) }, statusLabel(job.status)),
        el('span', { style: { fontFamily: 'var(--mono)', fontSize: '10.5px', color: statusColorVar(job.status), fontWeight: '700' } }, percentText(job))
      ),
      el('div', { className: 'list-title', title: job.title, style: { marginBottom: '2px' } }, job.title),
      el('div', { className: 'list-sub', style: { marginBottom: '7px' } }, job.phase_label || job.format_summary),
      errorHint(job),
      makeProgressBar(job, true),
      el(
        'div',
        { className: 'inline-bar', style: { marginTop: '7px' } },
        el('span', { className: 'muted-note' }, `${job.speed || '—'} · ${job.size || '—'}`),
        el('div', { className: 'list-right' }, ...actions)
      )
    );
  }

  function formatJobListRow(job, isFinishedTab) {
    const actions = [];
    if (!isFinishedTab) {
      actions.push(el('button', { type: 'button', className: 'btn danger sm', onClick: () => stopJob(job.job_id) }, 'Stop'));
    } else {
      if (job.status === 'finished' && job.output_path) {
        actions.push(el('button', { type: 'button', className: 'btn accent-outline sm', onClick: () => openJobFile(job.job_id) }, 'Open'));
      }
      actions.push(el('button', { type: 'button', className: 'btn sm', onClick: () => openJobFolder(job.job_id) }, 'Folder'));
      actions.push(retryButton(job));
      actions.push(el('button', { type: 'button', className: 'btn danger sm', onClick: () => deleteJobFile(job.job_id) }, 'Del'));
      actions.push(el('button', { type: 'button', className: 'btn quiet sm', onClick: () => dismissJob(job.job_id) }, '×'));
    }

    return el(
      'div',
      { className: 'list-row' + (job.status === 'finished' ? ' finished-border' : !isFinishedTab ? ' accent-border' : '') },
      el('span', { className: 'dot', style: { color: statusColorVar(job.status) } }),
      el(
        'div',
        { className: 'list-main' },
        el('div', { className: 'list-title', title: job.title }, job.title),
        el('div', { className: 'list-sub' }, `${job.phase_label || ''} · ${job.speed || '—'} · ${job.size || '—'}`),
        errorHint(job)
      ),
      el('div', { style: { width: '90px', flexShrink: 0 } }, makeProgressBar(job, true)),
      el('span', { style: { fontFamily: 'var(--mono)', fontSize: '10.5px', width: '48px', textAlign: 'right', color: statusColorVar(job.status) } }, percentText(job)),
      el('div', { className: 'list-right' }, ...actions)
    );
  }

  function formatJobsCompactTable(jobs, isFinishedTab) {
    const tbl = el('div', { className: 'compact-table' });
    tbl.appendChild(
      el(
        'div',
        { className: 'compact-row header' },
        el('span', { style: { width: '74px' } }, 'Status'),
        el('span', { className: 'compact-title' }, 'Title'),
        el('span', { style: { width: '56px', textAlign: 'right' } }, 'Prog'),
        el('span', { style: { width: '135px', textAlign: 'right' } }, 'Actions')
      )
    );
    for (const job of jobs) {
      const actions = [];
      if (!isFinishedTab) {
        actions.push(el('button', { type: 'button', className: 'btn danger sm', onClick: () => stopJob(job.job_id) }, 'Stop'));
      } else {
        if (job.status === 'finished' && job.output_path) {
          actions.push(el('button', { type: 'button', className: 'btn accent-outline sm', onClick: () => openJobFile(job.job_id) }, 'Open'));
        }
        actions.push(retryButton(job));
        actions.push(el('button', { type: 'button', className: 'btn danger sm', onClick: () => deleteJobFile(job.job_id) }, 'Del'));
      }
      tbl.appendChild(
        el(
          'div',
          { className: 'compact-row' },
          el('span', { className: statusPillClass(job.status), style: { width: '74px', justifyContent: 'center' } }, statusLabel(job.status)),
          el('span', { className: 'compact-title', title: [job.title, job.error_hint].filter(Boolean).join('\n') }, job.title),
          el('span', { style: { fontFamily: 'var(--mono)', fontSize: '10.5px', width: '56px', textAlign: 'right', color: statusColorVar(job.status) } }, percentText(job)),
          el('div', { className: 'list-right', style: { width: '135px', justifyContent: 'flex-end' } }, ...actions)
        )
      );
    }
    return tbl;
  }

  // ---------- Active Tab Rendering ----------
  function togglePlaylistCollapse(key, whichTab) {
    if (state.collapsedPlaylists.has(key)) state.collapsedPlaylists.delete(key);
    else state.collapsedPlaylists.add(key);
    if (whichTab === 'active') renderActiveTab(true);
    else if (whichTab === 'finished') renderFinishedTab(true);
    else if (whichTab === 'queue') renderQueueTab(true);
  }

  function buildActivePlaylistGroupCard(playlistId, allJobs, allQueue) {
    const plActive = allJobs
      .filter((j) => j.playlist_id === playlistId && !isTerminal(j.status))
      .sort((a, b) => (a.playlist_index || 999999) - (b.playlist_index || 999999));
    const plQueued = allQueue
      .filter((q) => q.playlist_id === playlistId)
      .sort((a, b) => (a.playlist_index || 999999) - (b.playlist_index || 999999));
    const plTerminal = allJobs
      .filter((j) => j.playlist_id === playlistId && isTerminal(j.status))
      .sort((a, b) => (a.playlist_index || 999999) - (b.playlist_index || 999999));

    const first = plActive[0] || plQueued[0] || plTerminal[0] || {};
    const plTitle = first.playlist_title || 'Playlist';
    const plDir = first.directory || '';
    const plFmt = first.format_summary || '';
    const declaredTotal = first.playlist_total || 0;

    const dlCnt = plActive.filter((j) => j.status === 'extracting' || j.status === 'downloading').length;
    const ppCnt = plActive.filter((j) => j.status === 'postprocessing').length;
    const doneCnt = plTerminal.filter((j) => j.status === 'finished').length;
    const errCnt = plTerminal.filter((j) => j.status === 'error').length;
    const stopCnt = plTerminal.filter((j) => j.status === 'cancelled').length;
    const total = Math.max(plActive.length + plQueued.length + plTerminal.length, declaredTotal, 1);

    let activeSum = 0;
    for (const j of plActive) {
      if (j.status === 'postprocessing') activeSum += 0.95;
      else if (j.progress_known && typeof j.percent === 'number') activeSum += Math.min(1, Math.max(0, j.percent / 100));
    }
    const overallPct = Math.min(100, Math.max(0, Math.round(((doneCnt + activeSum) / total) * 100)));
    const collapseKey = `active:${playlistId}`;
    const isCollapsed = state.collapsedPlaylists.has(collapseKey);

    const bodyNodes = [];
    for (const job of plActive) {
      const pctKnown = job.progress_known && typeof job.percent === 'number';
      const pct = pctKnown ? Math.min(100, Math.max(0, job.percent)) : 0;
      const logOpen = state.expandedLogs.has(job.job_id);
      const pillCls = statusPillClass(job.status);
      const stText = statusLabel(job.status);

      bodyNodes.push(
        el(
          'div',
          { className: 'playlist-sub-card' },
          el(
            'div',
            { className: 'playlist-group-head' },
            el(
              'div',
              { className: 'playlist-sub-row-left' },
              el('span', { className: 'dot', style: { color: statusColorVar(job.status) } }),
              job.playlist_index ? el('span', { className: 'playlist-idx' }, `#${job.playlist_index}`) : null,
              el('span', { className: 'playlist-sub-title', title: job.title }, job.title)
            ),
            el(
              'div',
              { className: 'list-right' },
              el('button', {
                type: 'button',
                className: 'btn quiet sm',
                onClick: () => {
                  if (logOpen) state.expandedLogs.delete(job.job_id);
                  else state.expandedLogs.add(job.job_id);
                  renderActiveTab(true);
                },
              }, logOpen ? 'Hide log' : 'Log'),
              el('button', { type: 'button', className: 'btn danger sm', onClick: () => stopJob(job.job_id) }, 'Stop'),
              el('span', { className: pillCls }, stText)
            )
          ),
          makeProgressBar(job, true),
          el(
            'div',
            { className: 'inline-bar', style: { marginTop: '0' } },
            el('span', { className: 'muted-note' }, `${job.phase_label} · ${job.speed || '—'} · ${job.size || '—'} · ETA ${job.eta || '—'}`),
            el('span', { className: 'muted-note', style: { fontFamily: 'var(--mono)' } }, pctKnown && job.status === 'downloading' ? `${pct.toFixed(1)}%` : job.status === 'postprocessing' ? 'FFmpeg…' : 'Working…')
          ),
          logOpen && job.logs && job.logs.length
            ? el('pre', { className: 'log-box', style: { maxHeight: '100px' } }, job.logs.slice(-30).join('\n'))
            : null
        )
      );
    }

    if (plQueued.length) {
      bodyNodes.push(el('div', { className: 'playlist-sub-section' }, `Waiting in queue (${plQueued.length})`));
      for (const q of plQueued) {
        bodyNodes.push(
          el(
            'div',
            { className: 'playlist-sub-row' },
            el(
              'div',
              { className: 'playlist-sub-row-left' },
              q.playlist_index ? el('span', { className: 'playlist-idx' }, `#${q.playlist_index}`) : null,
              el('span', { className: 'playlist-sub-title', title: q.title }, q.title)
            ),
            el(
              'div',
              { className: 'list-right' },
              el('span', { className: 'pill' }, 'QUEUED'),
              el('button', { type: 'button', className: 'btn accent-outline sm', onClick: () => startQueueItemNow(q.id) }, 'Start Now'),
              el('button', { type: 'button', className: 'btn danger sm', onClick: () => removeQueueItem(q.id) }, '×')
            )
          )
        );
      }
    }

    if (plTerminal.length) {
      bodyNodes.push(el('div', { className: 'playlist-sub-section' }, `Completed / Finished (${plTerminal.length})`));
      for (const j of plTerminal) {
        const stLbl = j.status === 'finished' ? 'DONE' : j.status === 'error' ? 'FAILED' : 'STOPPED';
        bodyNodes.push(
          el(
            'div',
            { className: 'playlist-sub-row' },
            el(
              'div',
              { className: 'playlist-sub-row-left' },
              el('span', { className: 'dot', style: { color: statusColorVar(j.status) } }),
              j.playlist_index ? el('span', { className: 'playlist-idx' }, `#${j.playlist_index}`) : null,
              el('span', { className: 'playlist-sub-title muted', title: j.title }, j.title)
            ),
            el(
              'div',
              { className: 'list-right' },
              j.status === 'finished' && j.output_path
                ? el('button', { type: 'button', className: 'btn accent-outline sm', onClick: () => openJobFile(j.job_id) }, 'Open File')
                : j.status !== 'finished'
                  ? el('button', { type: 'button', className: 'btn sm', onClick: () => retryJobWithConflictCheck(j) }, 'Retry')
                  : null,
              el('span', { className: statusPillClass(j.status) }, stLbl)
            )
          )
        );
      }
    }

    return el(
      'div',
      { className: 'card accent-border playlist-group-card' },
      el(
        'div',
        { className: 'playlist-group-head' },
        el(
          'div',
          { className: 'playlist-group-left' },
          el('button', { type: 'button', className: 'btn quiet sm', onClick: () => togglePlaylistCollapse(collapseKey, 'active') }, isCollapsed ? '▸' : '▾'),
          el('span', { className: 'pill accent' }, 'PLAYLIST'),
          el('span', { className: 'playlist-group-title', title: plTitle }, plTitle)
        ),
        el(
          'div',
          { className: 'list-right' },
          plDir ? el('button', { type: 'button', className: 'btn sm', onClick: () => openFolderPath(plDir) }, 'Open Folder') : null,
          el('button', { type: 'button', className: 'btn danger sm', onClick: () => cancelPlaylist(playlistId) }, 'Stop Playlist')
        )
      ),
      el(
        'div',
        { className: 'playlist-group-pills' },
        el('span', { className: 'pill' + (doneCnt === total ? ' success' : '') }, `${doneCnt}/${total} done`),
        dlCnt > 0 ? el('span', { className: 'pill accent' }, `${dlCnt} downloading`) : null,
        ppCnt > 0 ? el('span', { className: 'pill blue' }, `${ppCnt} processing`) : null,
        plQueued.length > 0 ? el('span', { className: 'pill' }, `${plQueued.length} queued`) : null,
        errCnt > 0 ? el('span', { className: 'pill danger' }, `${errCnt} failed`) : null,
        stopCnt > 0 ? el('span', { className: 'pill amber' }, `${stopCnt} stopped`) : null,
        plFmt ? el('span', { className: 'muted-note' }, `${plFmt}${plDir ? ' · ' + plDir : ''}`) : null
      ),
      el(
        'div',
        { className: 'inline-bar', style: { marginTop: '0' } },
        el('span', { className: 'muted-note' }, `Overall playlist progress (${doneCnt} of ${total} completed)`),
        el('span', { className: 'muted-note', style: { fontFamily: 'var(--mono)', color: 'var(--accent)', fontWeight: '700' } }, `${overallPct}%`)
      ),
      el('div', { className: 'prog-track' }, el('div', { className: 'prog-fill running', style: { width: `${Math.max(2, overallPct)}%` } })),
      !isCollapsed ? el('div', { className: 'playlist-group-body' }, ...bodyNodes) : null
    );
  }

  function renderActiveTab(force = false) {
    const allJobs = state.server.jobs || [];
    const allQueue = state.server.queue || [];
    const activeJobs = allJobs.filter((j) => !isTerminal(j.status));
    if ($('active-summary')) {
      $('active-summary').textContent = `Downloading ${state.server.downloading_count || 0}/${state.server.max_concurrent || 2} · Processing ${state.server.processing_count || 0}/${state.server.max_concurrent_processing || 2}`;
    }
    if ($('stop-all-btn')) $('stop-all-btn').disabled = activeJobs.length === 0;

    const sig = JSON.stringify({
      v: state.app.viewMode,
      exp: [...state.expandedLogs],
      col: [...state.collapsedPlaylists],
      jobs: allJobs.map((j) => [j.job_id, j.playlist_id, j.status, j.percent, j.phase_label, j.speed, j.size, j.eta, j.logs ? j.logs.length : 0]),
      q: allQueue.filter((q) => q.playlist_id).map((q) => [q.id, q.playlist_id, q.title]),
    });
    if (!force && sig === state.lastActiveSig) return;
    state.lastActiveSig = sig;

    const container = $('active-container');
    if (!container) return;
    clearNode(container);

    if (!activeJobs.length) {
      container.appendChild(
        el(
          'div',
          { className: 'card empty-state' },
          el('h3', null, 'No active downloads right now'),
          el('p', null, state.server.queue_count > 0 ? `${state.server.queue_count} item(s) waiting in your Queue.` : 'Start a download from the Downloader tab or start your Queue.'),
          el(
            'div',
            { style: { display: 'flex', justifyContent: 'center', gap: '8px' } },
            el('button', { type: 'button', className: 'btn primary sm', onClick: () => switchTab('downloader') }, 'Go to Downloader'),
            state.server.queue_count > 0
              ? el('button', { type: 'button', className: 'btn sm', onClick: () => switchTab('queue') }, `Open Queue (${state.server.queue_count})`)
              : null
          )
        )
      );
      return;
    }

    const playlistIds = [];
    const seenPids = new Set();
    const standalone = [];
    for (const j of activeJobs) {
      if (j.playlist_id) {
        if (!seenPids.has(j.playlist_id)) {
          seenPids.add(j.playlist_id);
          playlistIds.push(j.playlist_id);
        }
      } else {
        standalone.push(j);
      }
    }

    const rootStack = el('div', { className: 'stack' });
    for (const pid of playlistIds) {
      rootStack.appendChild(buildActivePlaylistGroupCard(pid, allJobs, allQueue));
    }
    if (standalone.length) {
      if (state.app.viewMode === 'compact') {
        rootStack.appendChild(formatJobsCompactTable(standalone, false));
      } else if (state.app.viewMode === 'grid') {
        rootStack.appendChild(el('div', { className: 'view-grid' }, standalone.map((j) => formatJobGridCard(j, false))));
      } else if (state.app.viewMode === 'list') {
        rootStack.appendChild(el('div', { className: 'stack' }, standalone.map((j) => formatJobListRow(j, false))));
      } else {
        rootStack.appendChild(el('div', { className: 'stack' }, standalone.map((j) => formatJobCard(j, false))));
      }
    }
    container.appendChild(rootStack);
  }

  // ---------- Finished Tab Rendering ----------
  function buildFinishedPlaylistGroupCard(playlistId, items) {
    const sorted = [...items].sort((a, b) => (a.playlist_index || 999999) - (b.playlist_index || 999999));
    const first = sorted[0] || {};
    const plTitle = first.playlist_title || 'Playlist';
    const plDir = first.directory || '';
    const okCnt = sorted.filter((j) => j.status === 'finished').length;
    const errCnt = sorted.filter((j) => j.status === 'error').length;
    const stopCnt = sorted.filter((j) => j.status === 'cancelled').length;
    const collapseKey = `finished:${playlistId}`;
    const isCollapsed = state.collapsedPlaylists.has(collapseKey);

    return el(
      'div',
      { className: 'card playlist-group-card ' + (errCnt === 0 && stopCnt === 0 ? 'finished-border' : 'accent-border') },
      el(
        'div',
        { className: 'playlist-group-head' },
        el(
          'div',
          { className: 'playlist-group-left' },
          el('button', { type: 'button', className: 'btn quiet sm', onClick: () => togglePlaylistCollapse(collapseKey, 'finished') }, isCollapsed ? '▸' : '▾'),
          el('span', { className: 'pill success' }, 'PLAYLIST'),
          el('span', { className: 'playlist-group-title', title: plTitle }, plTitle)
        ),
        el(
          'div',
          { className: 'list-right' },
          plDir ? el('button', { type: 'button', className: 'btn sm', onClick: () => openFolderPath(plDir) }, 'Open Folder') : null,
          stopCnt > 0 ? el('button', { type: 'button', className: 'btn accent-outline sm', onClick: () => rerunPlaylist(playlistId, 'stopped') }, 'Resume Stopped') : null,
          errCnt > 0 ? el('button', { type: 'button', className: 'btn sm', onClick: () => rerunPlaylist(playlistId, 'failed') }, 'Retry Failed') : null,
          el('button', { type: 'button', className: 'btn danger sm', onClick: () => deletePlaylistFiles(playlistId) }, 'Delete Files'),
          el('button', { type: 'button', className: 'btn quiet sm', onClick: () => dismissPlaylistJobs(playlistId) }, 'Clear')
        )
      ),
      el(
        'div',
        { className: 'playlist-group-pills' },
        el('span', { className: 'pill' }, `${sorted.length} items`),
        okCnt > 0 ? el('span', { className: 'pill success' }, `${okCnt} completed`) : null,
        errCnt > 0 ? el('span', { className: 'pill danger' }, `${errCnt} failed`) : null,
        stopCnt > 0 ? el('span', { className: 'pill amber' }, `${stopCnt} stopped`) : null,
        plDir ? el('span', { className: 'muted-note' }, plDir) : null
      ),
      !isCollapsed
        ? el(
            'div',
            { className: 'playlist-group-body' },
            sorted.map((job) => {
              const stLbl = job.status === 'finished' ? 'COMPLETED' : job.status === 'error' ? 'FAILED' : 'STOPPED';
              return el(
                'div',
                { className: 'playlist-sub-row' },
                el(
                  'div',
                  { className: 'playlist-sub-row-left' },
                  el('span', { className: 'dot', style: { color: statusColorVar(job.status) } }),
                  job.playlist_index ? el('span', { className: 'playlist-idx' }, `#${job.playlist_index}`) : null,
                  el('span', { className: 'playlist-sub-title', title: [job.title, job.error_hint].filter(Boolean).join('\n') }, job.title)
                ),
                el(
                  'div',
                  { className: 'list-right' },
                  job.size && job.size !== '—' ? el('span', { className: 'muted-note', style: { fontFamily: 'var(--mono)' } }, job.size) : null,
                  el('span', { className: statusPillClass(job.status) }, stLbl),
                  job.status === 'finished' && job.output_path
                    ? el('button', { type: 'button', className: 'btn accent-outline sm', onClick: () => openJobFile(job.job_id) }, 'Open File')
                    : retryButton(job),
                  el('button', { type: 'button', className: 'btn danger sm', onClick: () => deleteJobFile(job.job_id) }, 'Delete'),
                  el('button', { type: 'button', className: 'btn quiet sm', onClick: () => dismissJob(job.job_id) }, '×')
                )
              );
            })
          )
        : null
    );
  }

  function jobMatches(job, words) {
    const text = [job.title, job.playlist_title || '', ...job.urls, job.directory].join(' ').toLowerCase();
    return words.every((word) => text.includes(word));
  }

  function renderFinishedTab(force = false) {
    const allFinished = (state.server.jobs || []).filter((j) => isTerminal(j.status));
    const completed = allFinished.filter((j) => j.status === 'finished');
    const failed = allFinished.filter((j) => j.status === 'error');
    const stopped = allFinished.filter((j) => j.status === 'cancelled');

    if ($('finished-summary')) {
      $('finished-summary').textContent = `${completed.length} completed · ${failed.length} failed · ${stopped.length} stopped`;
    }

    const filterCounts = {
      all: allFinished.length,
      completed: completed.length,
      failed: failed.length,
      stopped: stopped.length,
    };
    const filterLabels = { all: 'All', completed: 'Completed', failed: 'Failed', stopped: 'Stopped' };
    document.querySelectorAll('#finished-filters [data-filter]').forEach((btn) => {
      const f = btn.dataset.filter;
      btn.textContent = `${filterLabels[f]} (${filterCounts[f]})`;
      btn.classList.toggle('active', f === state.finishedFilter);
    });

    if ($('resume-stopped-btn')) {
      $('resume-stopped-btn').hidden = stopped.length === 0;
      $('resume-stopped-btn').textContent = `Resume Stopped (${stopped.length})`;
    }
    if ($('redownload-failed-btn')) {
      $('redownload-failed-btn').hidden = failed.length === 0;
      $('redownload-failed-btn').textContent = `Redownload Failed (${failed.length})`;
    }
    if ($('clear-finished-btn')) $('clear-finished-btn').disabled = allFinished.length === 0;

    const byStatus =
      state.finishedFilter === 'completed'
        ? completed
        : state.finishedFilter === 'failed'
        ? failed
        : state.finishedFilter === 'stopped'
        ? stopped
        : allFinished;
    const words = state.finishedSearch.toLowerCase().split(/\s+/).filter(Boolean);
    const visible = byStatus.filter((job) => jobMatches(job, words));
    // The server lists the newest first.
    if (state.finishedSort === 'oldest') visible.reverse();
    if (state.finishedSort === 'title') visible.sort((a, b) => a.title.localeCompare(b.title));
    // These act on the whole list, which would be surprising while a search hides part of it.
    if ($('finished-bulk')) $('finished-bulk').hidden = words.length > 0;
    if ($('clear-finished-btn')) $('clear-finished-btn').hidden = words.length > 0;

    if ($('delete-filtered-btn')) {
      $('delete-filtered-btn').disabled = visible.length === 0;
      $('delete-filtered-btn').textContent =
        state.finishedFilter === 'all'
          ? 'Delete All Files'
          : `Delete ${filterLabels[state.finishedFilter]} Files`;
    }

    const sig = JSON.stringify({
      v: state.app.viewMode,
      f: state.finishedFilter,
      s: [words, state.finishedSort],
      exp: [...state.expandedLogs],
      col: [...state.collapsedPlaylists],
      jobs: visible.map((j) => [j.job_id, j.playlist_id, j.status, j.output_path, j.logs ? j.logs.length : 0]),
    });
    if (!force && sig === state.lastFinishedSig) return;
    state.lastFinishedSig = sig;

    const container = $('finished-container');
    if (!container) return;
    clearNode(container);

    if (!visible.length) {
      container.appendChild(
        el(
          'div',
          { className: 'card empty-state' },
          el('h3', null, words.length ? 'Nothing matches your search' : allFinished.length ? `No ${state.finishedFilter} downloads` : 'No finished downloads yet'),
          el('p', null, 'Completed, failed, and stopped downloads appear here with Open File, Resume, Redownload, and Delete File controls.')
        )
      );
      return;
    }

    const plOrder = [];
    const plMap = new Map();
    const standalone = [];
    for (const j of visible) {
      if (j.playlist_id) {
        if (!plMap.has(j.playlist_id)) {
          plOrder.push(j.playlist_id);
          plMap.set(j.playlist_id, []);
        }
        plMap.get(j.playlist_id).push(j);
      } else {
        standalone.push(j);
      }
    }

    const rootStack = el('div', { className: 'stack' });
    for (const pid of plOrder) {
      rootStack.appendChild(buildFinishedPlaylistGroupCard(pid, plMap.get(pid)));
    }
    if (standalone.length) {
      if (state.app.viewMode === 'compact') {
        rootStack.appendChild(formatJobsCompactTable(standalone, true));
      } else if (state.app.viewMode === 'grid') {
        rootStack.appendChild(el('div', { className: 'view-grid' }, standalone.map((j) => formatJobGridCard(j, true))));
      } else if (state.app.viewMode === 'list') {
        rootStack.appendChild(el('div', { className: 'stack' }, standalone.map((j) => formatJobListRow(j, true))));
      } else {
        rootStack.appendChild(el('div', { className: 'stack' }, standalone.map((j) => formatJobCard(j, true))));
      }
    }
    container.appendChild(rootStack);
  }

  // ---------- Queue Tab Rendering + Inline Settings Editor ----------
  function openQueueEditor(item) {
    if (state.editingQueueId === item.id) {
      state.editingQueueId = null;
      state.editDraft = null;
      renderQueueTab(true);
      return;
    }
    const p = item.payload || {};
    state.editingQueueId = item.id;
    state.editDraft = {
      url: (item.urls && item.urls[0]) || '',
      settings: sanitizeDownloadSettings(p),
    };
    renderQueueTab(true);
  }

  function buildQueueEditorNode(item) {
    const draft = state.editDraft;
    if (!draft) return null;
    const s = draft.settings;

    const urlInput = el('input', {
      type: 'text',
      value: draft.url,
      onInput: (e) => {
        draft.url = e.target.value;
      },
    });

    const modeSel = el(
      'select',
      {
        onChange: (e) => {
          s.downloadMode = e.target.value;
          renderQueueTab(true);
        },
      },
      el('option', { value: 'video-audio' }, 'Video + audio'),
      el('option', { value: 'audio-only' }, 'Audio only'),
      el('option', { value: 'video-only' }, 'Video only')
    );
    modeSel.value = s.downloadMode;

    const resSel = el(
      'select',
      {
        onChange: (e) => {
          s.resolution = e.target.value;
        },
      },
      el('option', { value: 'best' }, 'Best'),
      el('option', { value: '2160' }, '2160p (4K)'),
      el('option', { value: '1440' }, '1440p'),
      el('option', { value: '1080' }, '1080p'),
      el('option', { value: '720' }, '720p'),
      el('option', { value: '480' }, '480p'),
      el('option', { value: '360' }, '360p')
    );
    resSel.value = s.resolution;

    const contSel = el(
      'select',
      {
        onChange: (e) => {
          s.videoContainer = e.target.value;
        },
      },
      el('option', { value: 'default' }, 'Auto'),
      el('option', { value: 'mp4' }, 'MP4'),
      el('option', { value: 'mkv' }, 'MKV'),
      el('option', { value: 'webm' }, 'WebM')
    );
    contSel.value = s.videoContainer;

    const audFmtSel = el(
      'select',
      {
        onChange: (e) => {
          s.audioFormat = e.target.value;
        },
      },
      ...['mp3', 'm4a', 'opus', 'flac', 'wav', 'aac', 'vorbis', 'alac', 'best'].map((f) =>
        el('option', { value: f }, f === 'best' ? 'Best' : f.toUpperCase())
      )
    );
    audFmtSel.value = s.audioFormat;

    const audQualSel = el(
      'select',
      {
        onChange: (e) => {
          s.audioQuality = e.target.value;
        },
      },
      el('option', { value: 'default' }, 'Default'),
      el('option', { value: '0' }, 'Best VBR'),
      el('option', { value: '320K' }, '320 kbps'),
      el('option', { value: '192K' }, '192 kbps'),
      el('option', { value: '128K' }, '128 kbps')
    );
    audQualSel.value = s.audioQuality;

    const dirInput = el('input', {
      type: 'text',
      value: s.directory,
      placeholder: 'App folder',
      onInput: (e) => {
        s.directory = e.target.value;
      },
    });

    const tplInput = el('input', {
      type: 'text',
      value: s.outputTemplate,
      placeholder: '%(title)s [%(id)s].%(ext)s',
      onInput: (e) => {
        s.outputTemplate = e.target.value;
      },
    });

    const playlistSel = el(
      'select',
      {
        onChange: (e) => {
          s.playlistMode = e.target.value;
        },
      },
      el('option', { value: 'no-playlist' }, 'Single video'),
      el('option', { value: 'yes-playlist' }, 'Entire playlist'),
      el('option', { value: 'default' }, 'Auto')
    );
    playlistSel.value = s.playlistMode;

    const cookiesSel = el(
      'select',
      {
        onChange: (e) => {
          s.cookiesBrowser = e.target.value;
        },
      },
      el('option', { value: 'none' }, 'None'),
      el('option', { value: 'extension' }, 'Browser (via Extension)'),
      el('option', { value: 'chrome' }, 'Chrome (via Extension)'),
      el('option', { value: 'edge' }, 'Edge (via Extension)'),
      el('option', { value: 'firefox' }, 'Firefox'),
      el('option', { value: 'brave' }, 'Brave')
    );
    cookiesSel.value = s.cookiesBrowser;

    const clipStartInput = el('input', {
      type: 'text',
      value: s.clipStart,
      placeholder: '00:00:00',
      onInput: (e) => {
        s.clipStart = e.target.value;
      },
    });
    const clipEndInput = el('input', {
      type: 'text',
      value: s.clipEnd,
      placeholder: '00:05:00',
      onInput: (e) => {
        s.clipEnd = e.target.value;
      },
    });

    const makeCheck = (key, label) =>
      el(
        'label',
        { className: 'check-row' },
        el('input', {
          type: 'checkbox',
          checked: !!s[key],
          onChange: (e) => {
            s[key] = e.target.checked;
          },
        }),
        el('span', null, label)
      );

    return el(
      'div',
      { className: 'queue-editor' },
      el('div', { className: 'field' }, el('label', null, 'URL'), urlInput),
      el(
        'div',
        { className: 'field-row-3', style: { marginTop: '8px' } },
        el('div', { className: 'field' }, el('label', null, 'Mode'), modeSel),
        s.downloadMode === 'audio-only'
          ? el('div', { className: 'field' }, el('label', null, 'Audio format'), audFmtSel)
          : el('div', { className: 'field' }, el('label', null, 'Resolution'), resSel),
        s.downloadMode === 'audio-only'
          ? el('div', { className: 'field' }, el('label', null, 'Quality'), audQualSel)
          : el('div', { className: 'field' }, el('label', null, 'Container'), contSel)
      ),
      el(
        'div',
        { className: 'field-row-2', style: { marginTop: '8px' } },
        el(
          'div',
          { className: 'field' },
          el('label', null, 'Download folder'),
          el(
            'div',
            { className: 'input-action' },
            dirInput,
            el(
              'button',
              {
                type: 'button',
                className: 'btn sm',
                onClick: async () => {
                  try {
                    const res = await apiRequest('POST', '/pick-folder', { initial_dir: s.directory || '' });
                    if (res && !res.cancelled && res.path) {
                      s.directory = res.path;
                      dirInput.value = res.path;
                    }
                  } catch (e) {
                    showToast(e.message);
                  }
                },
              },
              'Browse…'
            )
          )
        ),
        el('div', { className: 'field' }, el('label', null, 'Filename template'), tplInput)
      ),
      el(
        'div',
        { className: 'field-row-3', style: { marginTop: '8px' } },
        el('div', { className: 'field' }, el('label', null, 'Playlist'), playlistSel),
        el('div', { className: 'field' }, el('label', null, 'Clip start'), clipStartInput),
        el('div', { className: 'field' }, el('label', null, 'Clip end'), clipEndInput)
      ),
      el(
        'div',
        { className: 'field-row-2', style: { marginTop: '8px', alignItems: 'end' } },
        el('div', { className: 'field' }, el('label', null, 'Browser cookies'), cookiesSel),
        el(
          'div',
          { className: 'chip-row' },
          makeCheck('compatible', 'H.264 MP4'),
          makeCheck('thumbnail', 'Thumbnail'),
          makeCheck('metadata', 'Metadata'),
          makeCheck('subtitles', 'Subtitles'),
          makeCheck('sponsorblock', 'SponsorBlock'),
          makeCheck('splitChapters', 'Split chapters'),
          makeCheck('skipDownloaded', 'Skip downloaded')
        )
      ),
      el(
        'div',
        { className: 'inline-bar', style: { marginTop: '10px', justifyContent: 'flex-end' } },
        el(
          'button',
          {
            type: 'button',
            className: 'btn quiet sm',
            onClick: () => {
              state.editingQueueId = null;
              state.editDraft = null;
              renderQueueTab(true);
            },
          },
          'Cancel'
        ),
        el(
          'button',
          {
            type: 'button',
            className: 'btn primary sm',
            onClick: async () => {
              const parsed = parseUrls(draft.url);
              if (!parsed.valid.length) {
                showToast('Enter a valid HTTP or HTTPS URL.');
                return;
              }
              try {
                const payload = await buildPayloadWithCookies(draft.settings, [parsed.valid[0]]);
                await apiRequest('POST', '/queue/update', {
                  id: item.id,
                  payload,
                });
                state.editingQueueId = null;
                state.editDraft = null;
                showToast('Queue item settings updated.');
                await pollStateOnce(true);
              } catch (e) {
                showToast(e.message);
              }
            },
          },
          'Save Changes'
        )
      )
    );
  }

  // When an item starts by itself, and why it is waiting.
  function waitingNote(item) {
    const parts = [];
    if (item.start_at) {
      const at = new Date(item.start_at * 1000);
      parts.push(`Starts ${at.toLocaleString([], { weekday: 'short', hour: '2-digit', minute: '2-digit' })}`);
    }
    if (item.note) parts.push(item.note);
    return parts.length ? el('div', { className: 'job-hint' }, parts.join(' · ')) : null;
  }

  function renderQueueTab(force = false) {
    const queue = state.server.queue || [];
    const running = !!state.server.queue_running;
    if ($('queue-summary')) {
      $('queue-summary').textContent = `${queue.length} queued · Queue is ${running ? 'Running' : 'Ready (click Start Queue)'}`;
    }
    if ($('queue-start-btn')) {
      $('queue-start-btn').hidden = running;
      $('queue-start-btn').disabled = !state.connected || queue.length === 0;
    }
    if ($('queue-pause-btn')) {
      $('queue-pause-btn').hidden = !running;
    }
    if ($('queue-apply-all')) $('queue-apply-all').disabled = !state.connected || queue.length === 0;
    if ($('queue-clear-btn')) $('queue-clear-btn').disabled = !state.connected || queue.length === 0;

    if (state.editingQueueId && !queue.some((q) => q.id === state.editingQueueId)) {
      state.editingQueueId = null;
      state.editDraft = null;
    }
    if (state.editingQueueId && !force) return;

    const sig = JSON.stringify({
      v: state.app.viewMode,
      ed: state.editingQueueId,
      col: [...state.collapsedPlaylists],
      q: queue.map((i) => [i.id, i.playlist_id, i.title, i.format_summary, i.directory, i.start_at, i.note]),
    });
    if (!force && sig === state.lastQueueSig) return;
    state.lastQueueSig = sig;

    const container = $('queue-container');
    if (!container) return;
    clearNode(container);

    if (!queue.length) {
      container.appendChild(
        el(
          'div',
          { className: 'card empty-state' },
          el('h3', null, 'Your download queue is empty'),
          el('p', null, 'Use "Add to Queue" in the Downloader tab or Quick Add above. Items wait here until you click Start Queue.'),
          el('button', { type: 'button', className: 'btn primary sm', onClick: () => switchTab('downloader') }, 'Go to Downloader')
        )
      );
      return;
    }

    const makeItemActions = (item, idx) => [
      el('button', { type: 'button', className: 'btn accent-outline sm', onClick: () => startQueueItemNow(item.id) }, 'Start Now'),
      el('button', { type: 'button', className: 'btn sm', onClick: () => openQueueEditor(item) }, state.editingQueueId === item.id ? 'Close' : 'Edit'),
      el('button', { type: 'button', className: 'btn quiet sm', disabled: idx === 0, onClick: () => moveQueueItem(item.id, -1) }, '↑'),
      el('button', { type: 'button', className: 'btn quiet sm', disabled: idx === queue.length - 1, onClick: () => moveQueueItem(item.id, 1) }, '↓'),
      el('button', { type: 'button', className: 'btn danger sm', onClick: () => removeQueueItem(item.id) }, '×'),
    ];

    const plOrder = [];
    const plMap = new Map();
    const standalone = [];
    queue.forEach((item, globalIdx) => {
      if (item.playlist_id) {
        if (!plMap.has(item.playlist_id)) {
          plOrder.push(item.playlist_id);
          plMap.set(item.playlist_id, []);
        }
        plMap.get(item.playlist_id).push({ item, globalIdx });
      } else {
        standalone.push({ item, globalIdx });
      }
    });

    const rootStack = el('div', { className: 'stack' });

    for (const pid of plOrder) {
      const entries = plMap.get(pid);
      const first = entries[0].item;
      const plTitle = first.playlist_title || 'Playlist';
      const collapseKey = `queue:${pid}`;
      const isCollapsed = state.collapsedPlaylists.has(collapseKey);

      rootStack.appendChild(
        el(
          'div',
          { className: 'card accent-border playlist-group-card' },
          el(
            'div',
            { className: 'playlist-group-head' },
            el(
              'div',
              { className: 'playlist-group-left' },
              el('button', { type: 'button', className: 'btn quiet sm', onClick: () => togglePlaylistCollapse(collapseKey, 'queue') }, isCollapsed ? '▸' : '▾'),
              el('span', { className: 'pill accent' }, 'PLAYLIST'),
              el('span', { className: 'playlist-group-title', title: plTitle }, plTitle),
              el('span', { className: 'pill' }, `${entries.length} queued`)
            ),
            el(
              'div',
              { className: 'list-right' },
              el('button', { type: 'button', className: 'btn accent-outline sm', onClick: () => startPlaylistQueue(pid) }, 'Start Playlist'),
              el('button', { type: 'button', className: 'btn danger sm', onClick: () => removePlaylistFromQueue(pid) }, 'Remove Playlist')
            )
          ),
          el('div', { className: 'muted-note' }, `${first.format_summary} · ${first.directory || 'App folder'}`),
          !isCollapsed
            ? el(
                'div',
                { className: 'playlist-group-body' },
                entries.map(({ item, globalIdx }) => {
                  const isEditing = state.editingQueueId === item.id;
                  return el(
                    'div',
                    { className: 'playlist-sub-card', style: isEditing ? { borderColor: 'var(--border-accent)' } : {} },
                    el(
                      'div',
                      { className: 'playlist-group-head' },
                      el(
                        'div',
                        { className: 'playlist-sub-row-left' },
                        el('span', { className: 'step-badge' }, `#${item.playlist_index || globalIdx + 1}`),
                        el('span', { className: 'playlist-sub-title', title: item.title }, item.title),
                        waitingNote(item)
                      ),
                      el('div', { className: 'list-right' }, ...makeItemActions(item, globalIdx))
                    ),
                    isEditing ? buildQueueEditorNode(item) : null
                  );
                })
              )
            : null
        )
      );
    }

    if (standalone.length) {
      if (state.app.viewMode === 'compact' && !state.editingQueueId) {
        const tbl = el('div', { className: 'compact-table' });
        tbl.appendChild(
          el(
            'div',
            { className: 'compact-row header' },
            el('span', { style: { width: '28px' } }, '#'),
            el('span', { className: 'compact-title' }, 'Link / Title'),
            el('span', { style: { width: '130px' } }, 'Format'),
            el('span', { style: { width: '170px', textAlign: 'right' } }, 'Actions')
          )
        );
        standalone.forEach(({ item, globalIdx }, idx) => {
          tbl.appendChild(
            el(
              'div',
              { className: 'compact-row' },
              el('span', { className: 'step-badge' }, String(idx + 1).padStart(2, '0')),
              el('span', { className: 'compact-title', title: item.title }, item.title, waitingNote(item)),
              el('span', { className: 'muted-note', style: { width: '130px', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' } }, item.format_summary),
              el('div', { className: 'list-right', style: { width: '170px', justifyContent: 'flex-end' } }, ...makeItemActions(item, globalIdx))
            )
          );
        });
        rootStack.appendChild(tbl);
      } else if (state.app.viewMode === 'grid' && !state.editingQueueId) {
        rootStack.appendChild(
          el(
            'div',
            { className: 'view-grid' },
            standalone.map(({ item, globalIdx }, idx) =>
              el(
                'div',
                { className: 'card' },
                el(
                  'div',
                  { className: 'inline-bar', style: { marginTop: '0', marginBottom: '5px' } },
                  el('span', { className: 'step-badge' }, `#${idx + 1}`),
                  el('span', { className: 'muted-note' }, item.directory || 'App folder')
                ),
                el('div', { className: 'list-title', title: item.title, style: { marginBottom: '2px' } }, item.title),
                el('div', { className: 'list-sub', style: { marginBottom: '8px' } }, item.format_summary),
                waitingNote(item),
                el('div', { className: 'list-right' }, ...makeItemActions(item, globalIdx))
              )
            )
          )
        );
      } else {
        const wrap = el('div', { className: 'stack' });
        standalone.forEach(({ item, globalIdx }, idx) => {
          const isEditing = state.editingQueueId === item.id;
          const card = el(
            'div',
            { className: state.app.viewMode === 'list' && !isEditing ? 'list-row' : 'card' + (isEditing ? ' accent-border' : '') },
            el(
              'div',
              { style: { display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: '10px', width: '100%' } },
              el(
                'div',
                { style: { display: 'flex', alignItems: 'center', gap: '9px', minWidth: 0, flex: 1 } },
                el('span', { className: 'step-badge' }, String(idx + 1).padStart(2, '0')),
                el(
                  'div',
                  { className: 'list-main' },
                  el('div', { className: 'list-title', title: item.title }, item.title),
                  el('div', { className: 'list-sub', title: `${item.format_summary} · ${item.directory || 'App folder'}` }, `${item.format_summary} · ${item.directory || 'App folder'}`),
                  waitingNote(item)
                )
              ),
              el('div', { className: 'list-right' }, ...makeItemActions(item, globalIdx))
            ),
            isEditing ? buildQueueEditorNode(item) : null
          );
          wrap.appendChild(card);
        });
        rootStack.appendChild(wrap);
      }
    }

    container.appendChild(rootStack);
  }

  // ---------- Persistent Bottom Live Process Bar ----------
  function renderBottomBar() {
    const dot = $('bottom-dot');
    const title = $('bottom-title');
    const sub = $('bottom-sub');
    const right = $('bottom-right');
    if (!dot || !title || !sub || !right) return;
    clearNode(right);

    const primary = state.server.primary;
    if (state.connected && primary && !isTerminal(primary.status)) {
      dot.style.color = statusColorVar(primary.status);
      title.textContent = primary.title || 'Active download';
      const parts = [primary.phase_label || statusLabel(primary.status)];
      if (primary.speed && primary.speed !== '—') parts.push(primary.speed);
      if (primary.size && primary.size !== '—') parts.push(primary.size);
      if (primary.eta && primary.eta !== '—') parts.push(`ETA ${primary.eta}`);
      sub.textContent = parts.join(' · ');

      const progWrap = el('div', { className: 'bottom-prog' }, makeProgressBar(primary, true));
      right.appendChild(progWrap);
      right.appendChild(
        el('span', { style: { fontFamily: 'var(--mono)', fontSize: '10.5px', fontWeight: '700', color: statusColorVar(primary.status), minWidth: '42px', textAlign: 'right' } }, percentText(primary))
      );
      right.appendChild(el('button', { type: 'button', className: 'btn sm', onClick: () => switchTab('active') }, 'Active'));
      right.appendChild(el('button', { type: 'button', className: 'btn danger sm', onClick: () => stopJob(primary.job_id) }, 'Stop'));
      return;
    }

    // Default idle state when nothing is running
    dot.style.color = state.connected ? 'var(--success)' : 'var(--amber)';
    title.textContent = state.connected ? 'No active downloads' : 'Desktop companion offline';
    sub.textContent = state.connected
      ? `Local API 127.0.0.1:${state.port} · DL max ${state.app.maxConcurrent} · FFmpeg max ${state.app.maxConcurrentProcessing}`
      : 'Open yt-dlp Studio or configure connection in Setup';

    if (state.server.queue_count > 0) {
      right.appendChild(
        el('button', { type: 'button', className: 'btn sm', onClick: () => switchTab('queue') }, `Queue: ${state.server.queue_count}`)
      );
    }
    if (state.server.finished_count > 0) {
      right.appendChild(
        el('button', { type: 'button', className: 'btn accent-outline sm', onClick: () => switchTab('finished') }, `Finished: ${state.server.finished_count}`)
      );
    }
  }

  // ---------- Setup Tab ----------
  function renderYtDlpUpdate() {
    const yt = (state.connected && state.server.ytdlp) || null;
    if (!$('ytdlp-update') || !$('ytdlp-status')) return;
    $('ytdlp-update').disabled = !yt || yt.updating;
    $('ytdlp-update').textContent = yt && yt.updating ? 'Updating…' : 'Update yt-dlp';
    const version = yt && yt.version ? `yt-dlp ${yt.version}${yt.outdated ? ' is getting old. Update it if downloads fail.' : ''}` : '';
    $('ytdlp-status').textContent = yt ? [version, yt.message].filter(Boolean).join(' · ') : '';
  }

  function renderSetupTab(errMessage) {
    const list = $('tools-list');
    const msg = $('setup-message');
    const ver = $('engine-version');
    if (!list || !msg) return;
    clearNode(list);

    const s = state.session;
    if (ver) ver.textContent = s && s.version ? `NATIVE RUST v${s.version}` : 'NATIVE RUST';

    const rows = [
      { name: 'yt-dlp', ok: !!(s && s.ytdlp), path: (s && s.ytdlp_path) || 'Not detected' },
      { name: 'FFmpeg', ok: !!(s && s.ffmpeg), path: (s && s.ffmpeg_path) || 'Not detected' },
      { name: 'FFprobe', ok: !!(s && s.ffprobe), path: (s && s.ffprobe_path) || 'Not detected' },
      { name: 'Deno (JS runtime)', ok: !!(s && s.deno), path: (s && s.deno_path) || 'Optional / not detected' },
    ];

    for (const r of rows) {
      list.appendChild(
        el(
          'div',
          { className: 'tool-row' },
          el(
            'div',
            { className: 'tool-left' },
            el('span', { className: 'dot', style: { color: state.connected ? (r.ok ? 'var(--success)' : 'var(--amber)') : 'var(--muted)' } }),
            el('span', null, r.name)
          ),
          el('span', { className: 'tool-path', title: r.path }, state.connected ? r.path : 'Connect to inspect')
        )
      );
    }

    renderYtDlpUpdate();
    if (state.connected) {
      msg.textContent = state.managed
        ? `Connected automatically via Native Messaging on 127.0.0.1:${state.port}.`
        : `Connected via manual key on 127.0.0.1:${state.port}.`;
    } else {
      msg.textContent = errMessage || 'Start yt-dlp Studio desktop app (or click "Add to Chrome/Edge" in Setup & Extension to register the native host).';
    }
  }

  // ---------- Server Actions ----------
  async function fetchPlaylistItems(urlOverride, silentToast = false) {
    const prev = buildCommandPreview(state.dl, state.urlsText);
    const targetUrl = urlOverride || (prev.valid.length === 1 ? prev.valid[0] : '');
    if (!targetUrl) {
      showToast('Enter a single playlist URL first.');
      return null;
    }
    if (!state.connected) {
      showToast('Connect to yt-dlp Studio desktop app first.');
      return null;
    }
    if (state.dl.playlistMode === 'no-playlist') {
      state.dl.playlistMode = 'yes-playlist';
      if ($('playlistMode')) $('playlistMode').value = 'yes-playlist';
      scheduleSavePreferences();
    }

    state.playlist.fetching = true;
    state.playlist.sourceUrl = targetUrl;
    state.playlist.error = '';
    renderCommandPreview();

    try {
      const reqBody = {
        url: targetUrl,
        playlistItems: state.dl.playlistItems.trim(),
        execMode: state.dl.execMode,
        cookiesBrowser: state.dl.cookiesBrowser,
        youtubeSupport: state.dl.youtubeSupport,
      };
      if (usesExtensionCookies(state.dl)) {
        const txt = await exportCookiesForUrls([targetUrl]);
        if (txt) reqBody.cookiesTxt = txt;
      }

      const res = await apiRequest('POST', '/playlist/fetch', reqBody);
      // Ignore stale response if URL changed while fetching
      const nowPrev = buildCommandPreview(state.dl, state.urlsText);
      if (nowPrev.valid.length !== 1 || nowPrev.valid[0] !== targetUrl) {
        state.playlist.fetching = false;
        renderCommandPreview();
        return null;
      }

      const entries = Array.isArray(res.entries) ? res.entries : [];
      state.playlist.fetching = false;
      state.playlist.sourceUrl = targetUrl;
      state.playlist.title = res.title || 'Playlist';
      state.playlist.uploader = res.uploader || '';
      state.playlist.isPlaylist = !!res.is_playlist;
      state.playlist.entries = entries;
      state.playlist.selected = new Set(entries.map((_, i) => i));
      state.playlist.filter = '';
      state.playlist.error = '';
      renderCommandPreview();

      if (!silentToast) {
        const isAudio = state.dl.downloadMode === 'audio-only';
        const word = isAudio
          ? entries.length === 1 ? 'audio' : 'audios'
          : entries.length === 1 ? 'video' : 'videos';
        showToast(`Fetched ${entries.length} playlist ${word}.`);
      }
      return entries;
    } catch (e) {
      state.playlist.fetching = false;
      state.playlist.error = e.message || 'Could not fetch playlist.';
      renderCommandPreview();
      showToast(state.playlist.error);
      return null;
    }
  }

  function generatePlaylistBatchId() {
    if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
      return crypto.randomUUID();
    }
    return 'pl-' + Date.now().toString(36) + '-' + Math.random().toString(36).slice(2, 10);
  }

  async function buildPlaylistBatchPayloadWithCookies(entries) {
    const cleanSettings = {
      ...state.dl,
      playlistMode: 'no-playlist',
      playlistItems: '',
    };
    const items = entries.map((e, i) => ({
      url: e.url,
      title: e.title,
      index: e.index || i + 1,
    }));
    const payload = {
      ...cleanSettings,
      playlistId: generatePlaylistBatchId(),
      playlistTitle: (state.playlist.title || '').trim() || 'Playlist',
      playlistTotal: entries.length,
      items,
      expandedPlaylist: true,
    };
    if (usesExtensionCookies(state.dl)) {
      const cookieUrls = [state.playlist.sourceUrl, ...entries.slice(0, 3).map((e) => e.url)].filter(Boolean);
      const txt = await exportCookiesForUrls(cookieUrls);
      if (txt) payload.cookiesTxt = txt;
    }
    return payload;
  }

  async function startDownloadFromDownloader() {
    const prev = renderCommandPreview();
    if (!prev.valid.length || prev.errors.length) {
      showToast(prev.errors[0] || 'Enter at least one valid URL.');
      return;
    }
    if (state.playlist.fetching) {
      showToast('Still fetching playlist items…');
      return;
    }
    if (prev.normalizedDir) rememberFolder(prev.normalizedDir);

    try {
      let entriesToRun = null;
      if (hasActivePlaylist(prev)) {
        entriesToRun = getSelectedPlaylistEntries();
        if (!entriesToRun.length) {
          showToast('Select at least one playlist item.');
          return;
        }
      } else if (shouldAutoExpandPlaylist(prev)) {
        showToast('Fetching playlist items so you can choose or exclude files first…');
        const fetched = await fetchPlaylistItems(prev.valid[0], true);
        if (fetched && fetched.length) {
          openPlaylistModal();
          showToast(`Fetched ${fetched.length} items — choose or exclude files, then start or queue.`);
        }
        return;
      }

      closePlaylistModal();
      const payload = entriesToRun
        ? await buildPlaylistBatchPayloadWithCookies(entriesToRun)
        : await buildPayloadWithCookies(state.dl, prev.valid);
      const res = await apiRequest('POST', '/start-batch', payload);
      const parts = [];
      if (res.started) parts.push(`Started ${res.started}`);
      if (res.queued) parts.push(`queued ${res.queued}`);
      if (entriesToRun && res.queued) {
        parts.push(`(DL max ${state.app.maxConcurrent} · Processing max ${state.app.maxConcurrentProcessing})`);
      }
      showToast(parts.join(' · ') || 'Download started.');
      await pollStateOnce(true);
      scheduleNextPoll();
      if (state.app.autoSwitchToActive) switchTab('active');
    } catch (e) {
      showToast(e.message);
    }
  }

  async function addToQueueFromDownloader() {
    const prev = renderCommandPreview();
    if (!prev.valid.length || prev.errors.length) {
      showToast(prev.errors[0] || 'Enter at least one valid URL.');
      return;
    }
    if (state.playlist.fetching) {
      showToast('Still fetching playlist items…');
      return;
    }
    if (prev.normalizedDir) rememberFolder(prev.normalizedDir);

    try {
      let entriesToQueue = null;
      if (hasActivePlaylist(prev)) {
        entriesToQueue = getSelectedPlaylistEntries();
        if (!entriesToQueue.length) {
          showToast('Select at least one playlist item.');
          return;
        }
      } else if (shouldAutoExpandPlaylist(prev)) {
        showToast('Fetching playlist items so you can choose or exclude files first…');
        const fetched = await fetchPlaylistItems(prev.valid[0], true);
        if (fetched && fetched.length) {
          openPlaylistModal();
          showToast(`Fetched ${fetched.length} items — choose or exclude files, then start or queue.`);
        }
        return;
      }

      closePlaylistModal();
      const payload = entriesToQueue
        ? await buildPlaylistBatchPayloadWithCookies(entriesToQueue)
        : await buildPayloadWithCookies(state.dl, prev.valid);
      const res = await apiRequest('POST', '/queue/add', payload);
      const count = res.count || (entriesToQueue ? entriesToQueue.length : prev.valid.length);
      showToast(`Added ${count} item(s) to Queue. Open Queue and click Start Queue when ready.`);
      await pollStateOnce(true);
    } catch (e) {
      showToast(e.message);
    }
  }

  async function openFolderPath(path) {
    try {
      await apiRequest('POST', '/jobs/open-folder', { path });
    } catch (e) {
      showToast(e.message);
    }
  }

  async function cancelPlaylist(playlistId) {
    try {
      const res = await apiRequest('POST', '/playlist/cancel', { playlist_id: playlistId });
      showToast(`Stopping playlist (${res.cancelled || 0} active stopped, ${res.removed_queued || 0} queued removed).`);
      await pollStateOnce(true);
    } catch (e) {
      showToast(e.message);
    }
  }

  async function startPlaylistQueue(playlistId) {
    try {
      await apiRequest('POST', '/playlist/start-queue', { playlist_id: playlistId });
      showToast('Playlist started.');
      await pollStateOnce(true);
      scheduleNextPoll();
    } catch (e) {
      showToast(e.message);
    }
  }

  async function removePlaylistFromQueue(playlistId) {
    try {
      const res = await apiRequest('POST', '/playlist/remove-queue', { playlist_id: playlistId });
      showToast(`Removed ${res.removed || 0} queued playlist item(s).`);
      await pollStateOnce(true);
    } catch (e) {
      showToast(e.message);
    }
  }

  async function dismissPlaylistJobs(playlistId) {
    try {
      const res = await apiRequest('POST', '/playlist/dismiss', { playlist_id: playlistId });
      showToast(`Cleared ${res.removed || 0} finished playlist item(s).`);
      await pollStateOnce(true);
    } catch (e) {
      showToast(e.message);
    }
  }

  async function deletePlaylistFiles(playlistId) {
    try {
      const res = await apiRequest('POST', '/playlist/delete-files', { playlist_id: playlistId });
      showToast(`Removed ${res.jobs_removed || 0} item(s) and moved ${res.files_deleted || 0} file(s) to the Recycle Bin.`);
      await pollStateOnce(true);
    } catch (e) {
      showToast(e.message);
    }
  }

  async function rerunPlaylist(playlistId, status) {
    try {
      const res = await apiRequest('POST', '/playlist/rerun', { playlist_id: playlistId, status });
      showToast(`Re-queued ${res.count || 0} playlist item(s).`);
      await pollStateOnce(true);
      scheduleNextPoll();
    } catch (e) {
      showToast(e.message);
    }
  }

  async function stopJob(jobId) {
    try {
      await apiRequest('POST', '/cancel', { job_id: jobId });
      showToast('Stopping download and cleaning up temporary files…');
      await pollStateOnce(true);
    } catch (e) {
      showToast(e.message);
    }
  }

  async function clearJobLogs(jobId) {
    try {
      await apiRequest('POST', '/jobs/clear-logs', { job_id: jobId });
      await pollStateOnce(true);
    } catch (e) {
      showToast(e.message);
    }
  }

  async function dismissJob(jobId) {
    try {
      await apiRequest('POST', '/jobs/dismiss', { job_id: jobId });
      await pollStateOnce(true);
    } catch (e) {
      showToast(e.message);
    }
  }

  async function deleteJobFile(jobId) {
    try {
      const res = await apiRequest('POST', '/jobs/delete-file', { job_id: jobId });
      showToast(res.deleted ? `Moved ${res.deleted} file(s) to the Recycle Bin.` : 'Entry removed. Its files were already gone.');
      await pollStateOnce(true);
    } catch (e) {
      showToast(e.message);
    }
  }

  async function openJobFile(jobId) {
    try {
      await apiRequest('POST', '/jobs/open-file', { job_id: jobId });
    } catch (e) {
      showToast(e.message);
    }
  }

  async function openJobFolder(jobId) {
    try {
      await apiRequest('POST', '/jobs/open-folder', { job_id: jobId });
    } catch (e) {
      showToast(e.message);
    }
  }

  async function retryJobWithConflictCheck(job) {
    try {
      await apiRequest('POST', '/jobs/retry', { job_id: job.job_id });
      showToast('Download started.');
      await pollStateOnce(true);
      scheduleNextPoll();
      if (state.app.autoSwitchToActive) switchTab('active');
    } catch (err) {
      if (err && err.status === 409) {
        openConflictModal(job);
      } else {
        showToast(err.message);
      }
    }
  }

  function openConflictModal(job) {
    state.conflictJob = job;
    const activeJob = (state.server.jobs || []).find((j) => !isTerminal(j.status));
    if ($('conflict-active-line')) {
      $('conflict-active-line').textContent = activeJob ? `Currently active: ${activeJob.title}` : 'All download slots are currently busy.';
    }
    if ($('conflict-target-line')) {
      $('conflict-target-line').textContent = `Requested: ${job.title}`;
    }
    if ($('conflict-modal')) $('conflict-modal').hidden = false;
  }

  function closeConflictModal() {
    state.conflictJob = null;
    if ($('conflict-modal')) $('conflict-modal').hidden = true;
  }

  async function startQueueItemNow(id) {
    try {
      await apiRequest('POST', '/queue/start-now', { id });
      showToast('Queued item started.');
      await pollStateOnce(true);
      scheduleNextPoll();
    } catch (e) {
      showToast(e.message);
    }
  }

  async function moveQueueItem(id, delta) {
    try {
      await apiRequest('POST', '/queue/move', { id, delta });
      await pollStateOnce(true);
    } catch (e) {
      showToast(e.message);
    }
  }

  async function removeQueueItem(id) {
    try {
      await apiRequest('POST', '/queue/remove', { id });
      await pollStateOnce(true);
    } catch (e) {
      showToast(e.message);
    }
  }

  function adjustConcurrency(which, nextVal) {
    if (which === 'dl') {
      const clamped = Math.min(32, Math.max(1, Math.round(Number(nextVal) || 1)));
      applyAppSettings({ ...state.app, maxConcurrent: clamped }, true);
    } else {
      const clamped = Math.min(16, Math.max(1, Math.round(Number(nextVal) || 1)));
      applyAppSettings({ ...state.app, maxConcurrentProcessing: clamped }, true);
    }
  }

  // ---------- Event Wiring ----------
  function bindEvents() {
    $('brand-home')?.addEventListener('click', () => switchTab('downloader'));
    $('toast-close')?.addEventListener('click', () => {
      $('toast').hidden = true;
    });

    document.querySelectorAll('.nav-tab').forEach((btn) => {
      btn.addEventListener('click', () => switchTab(btn.dataset.tab));
    });

    const openDesktop = async () => {
      if (!state.connected) {
        showToast('Desktop companion is offline.');
        return;
      }
      try {
        await apiRequest('POST', '/open', {});
        showToast('Opening yt-dlp Studio window…');
      } catch (e) {
        showToast(e.message);
      }
    };
    $('open-desktop-btn')?.addEventListener('click', openDesktop);
    $('setup-open-app')?.addEventListener('click', openDesktop);

    // Downloader inputs
    $('urls')?.addEventListener('input', (e) => {
      state.urlsText = e.target.value;
      renderCommandPreview();
      scheduleSavePreferences();
    });
    $('use-tab')?.addEventListener('click', () => captureCurrentTabUrl(true));
    $('paste-url')?.addEventListener('click', async () => {
      try {
        const text = await navigator.clipboard.readText();
        if (text) {
          state.urlsText = text.trim();
          $('urls').value = state.urlsText;
          renderCommandPreview();
          scheduleSavePreferences();
          showToast('Pasted URL from clipboard.');
        }
      } catch (_) {
        showToast('Clipboard read blocked by browser.');
      }
    });
    $('copy-url')?.addEventListener('click', () => {
      const prev = buildCommandPreview(state.dl, state.urlsText);
      const text = prev.valid.join('\n') || state.urlsText.trim();
      if (!text) return;
      navigator.clipboard.writeText(text).then(() => showToast('URL copied.')).catch(() => {});
    });
    $('sample-url')?.addEventListener('click', () => {
      state.urlsText = SAMPLE_URL;
      $('urls').value = SAMPLE_URL;
      renderCommandPreview();
      scheduleSavePreferences();
    });
    $('clear-urls')?.addEventListener('click', () => {
      state.urlsText = '';
      $('urls').value = '';
      renderCommandPreview();
      scheduleSavePreferences();
    });

    $('autoCapture')?.addEventListener('change', (e) => {
      state.autoCapture = e.target.checked;
      persistLocalSnapshot();
      if (state.autoCapture) captureCurrentTabUrl(false);
    });
    $('autoCopyUrl')?.addEventListener('change', (e) => {
      state.autoCopyUrl = e.target.checked;
      persistLocalSnapshot();
    });

    $('reset-settings')?.addEventListener('click', () => {
      state.dl = { ...DEFAULT_DOWNLOAD_SETTINGS };
      syncDownloaderControlsFromState();
      renderCommandPreview();
      scheduleSavePreferences();
      showToast('Download settings reset to defaults.');
    });

    document.querySelectorAll('#mode-grid .mode-card').forEach((btn) => {
      btn.addEventListener('click', () => {
        state.dl.downloadMode = btn.dataset.mode;
        syncDownloaderControlsFromState();
        renderCommandPreview();
        scheduleSavePreferences();
      });
    });

    document.querySelectorAll('#preset-row .preset-btn').forEach((btn) => {
      btn.addEventListener('click', () => applyPreset(btn.dataset.preset));
    });

    $('save-preset')?.addEventListener('click', async () => {
      const name = $('preset-name').value.trim();
      if (!name) {
        showToast('Type a name for the preset first.');
        return;
      }
      if (await changePresets('/presets/save', { name, settings: state.dl }, `Saved "${name}".`)) $('preset-name').value = '';
    });

    const bindField = (id, key, isCheckbox = false) => {
      const node = $(id);
      if (!node) return;
      const ev = isCheckbox || node.tagName === 'SELECT' ? 'change' : 'input';
      node.addEventListener(ev, () => {
        state.dl[key] = isCheckbox ? node.checked : node.value;
        if (key === 'audioFormat' || key === 'sponsorblock') syncDownloaderControlsFromState();
        renderCommandPreview();
        scheduleSavePreferences();
      });
    };

    bindField('playlistMode', 'playlistMode');
    bindField('playlistItems', 'playlistItems');
    bindField('resolution', 'resolution');
    bindField('videoContainer', 'videoContainer');
    bindField('compatible', 'compatible', true);
    bindField('audioFormat', 'audioFormat');
    bindField('audioQuality', 'audioQuality');
    bindField('directory', 'directory');
    bindField('outputTemplate', 'outputTemplate');
    bindField('shell', 'shell');
    bindField('execMode', 'execMode');
    bindField('thumbnail', 'thumbnail', true);
    bindField('metadata', 'metadata', true);
    bindField('chapters', 'chapters', true);
    bindField('subtitles', 'subtitles', true);
    bindField('sponsorblock', 'sponsorblock', true);
    bindField('subtitleLang', 'subtitleLang');
    bindField('clipStart', 'clipStart');
    bindField('clipEnd', 'clipEnd');
    bindField('cookiesBrowser', 'cookiesBrowser');
    bindField('youtubeSupport', 'youtubeSupport', true);
    bindField('splitChapters', 'splitChapters', true);
    bindField('skipDownloaded', 'skipDownloaded', true);
    bindField('extraArgs', 'extraArgs');

    document.querySelectorAll('[data-tpl]').forEach((btn) => {
      btn.addEventListener('click', () => {
        state.dl.outputTemplate = btn.dataset.tpl;
        $('outputTemplate').value = btn.dataset.tpl;
        renderCommandPreview();
        scheduleSavePreferences();
      });
    });

    $('browse-dir')?.addEventListener('click', async () => {
      if (!state.connected) {
        showToast('Connect to yt-dlp Studio desktop app to browse folders.');
        return;
      }
      try {
        const res = await apiRequest('POST', '/pick-folder', { initial_dir: state.dl.directory || '' });
        if (res && !res.cancelled && res.path) {
          state.dl.directory = res.path;
          $('directory').value = res.path;
          rememberFolder(res.path);
          renderCommandPreview();
          scheduleSavePreferences();
        }
      } catch (e) {
        showToast(e.message);
      }
    });

    $('open-dir')?.addEventListener('click', async () => {
      if (!state.connected) {
        showToast('Desktop companion is offline.');
        return;
      }
      try {
        await apiRequest('POST', '/jobs/open-folder', { path: state.dl.directory || '' });
      } catch (e) {
        showToast(e.message);
      }
    });

    $('start-download')?.addEventListener('click', startDownloadFromDownloader);
    $('add-to-queue')?.addEventListener('click', addToQueueFromDownloader);

    $('fetch-playlist-btn')?.addEventListener('click', () => fetchPlaylistItems());
    $('playlist-select-all')?.addEventListener('click', () => {
      state.playlist.selected = new Set(state.playlist.entries.map((_, i) => i));
      renderCommandPreview();
    });
    $('playlist-select-none')?.addEventListener('click', () => {
      state.playlist.selected = new Set();
      renderCommandPreview();
    });
    $('playlist-clear')?.addEventListener('click', () => {
      clearPlaylistState();
      renderCommandPreview();
    });
    $('playlist-filter')?.addEventListener('input', (e) => {
      state.playlist.filter = e.target.value;
      renderPlaylistPanel();
    });
    $('playlist-inline-start')?.addEventListener('click', startDownloadFromDownloader);
    $('playlist-inline-queue')?.addEventListener('click', addToQueueFromDownloader);
    $('playlist-popout-btn')?.addEventListener('click', openPlaylistModal);

    $('pl-modal-all')?.addEventListener('click', () => {
      state.playlist.selected = new Set(state.playlist.entries.map((_, i) => i));
      renderCommandPreview();
    });
    $('pl-modal-none')?.addEventListener('click', () => {
      state.playlist.selected = new Set();
      renderCommandPreview();
    });
    $('pl-modal-invert')?.addEventListener('click', () => {
      const next = new Set();
      state.playlist.entries.forEach((_, i) => {
        if (!state.playlist.selected.has(i)) next.add(i);
      });
      state.playlist.selected = next;
      renderCommandPreview();
    });
    $('pl-modal-filter')?.addEventListener('input', (e) => {
      state.playlist.filter = e.target.value;
      renderPlaylistPanel();
    });
    $('pl-modal-start')?.addEventListener('click', startDownloadFromDownloader);
    $('pl-modal-queue')?.addEventListener('click', addToQueueFromDownloader);
    $('pl-modal-cancel')?.addEventListener('click', closePlaylistModal);
    $('playlist-modal')?.addEventListener('click', (e) => {
      if (e.target === $('playlist-modal')) closePlaylistModal();
    });

    $('copy-command')?.addEventListener('click', () => {
      const prev = buildCommandPreview(state.dl, state.urlsText);
      navigator.clipboard.writeText(prev.commandText).then(() => showToast('Command copied to clipboard.')).catch(() => {});
    });

    $('save-bat')?.addEventListener('click', () => {
      const cmdPrev = buildCommandPreview({ ...state.dl, shell: 'cmd' }, state.urlsText);
      const bat = `@echo off\r\nchcp 65001 >nul\r\n${cmdPrev.commandText}\r\npause\r\n`;
      const blob = new Blob([bat], { type: 'application/octet-stream' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = 'yt-dlp-download.bat';
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
      showToast('Saved yt-dlp-download.bat');
    });

    $('flags-toggle')?.addEventListener('click', () => {
      state.flagsOpen = !state.flagsOpen;
      syncDownloaderControlsFromState();
    });

    $('advanced-toggle')?.addEventListener('click', () => {
      state.advancedOpen = !state.advancedOpen;
      syncDownloaderControlsFromState();
      scheduleSavePreferences();
    });

    // Queue tab controls
    $('queue-start-btn')?.addEventListener('click', async () => {
      try {
        await apiRequest('POST', '/queue/start', {});
        showToast('Queue started.');
        await pollStateOnce(true);
        scheduleNextPoll();
      } catch (e) {
        showToast(e.message);
      }
    });
    $('queue-pause-btn')?.addEventListener('click', async () => {
      try {
        await apiRequest('POST', '/queue/pause', {});
        showToast('Queue paused (active downloads will finish).');
        await pollStateOnce(true);
      } catch (e) {
        showToast(e.message);
      }
    });
    $('queue-apply-all')?.addEventListener('click', async () => {
      try {
        const res = await apiRequest('POST', '/queue/apply-all', { settings: state.dl });
        showToast(`Applied current Downloader settings to ${res.updated || 0} queued item(s).`);
        await pollStateOnce(true);
      } catch (e) {
        showToast(e.message);
      }
    });
    $('queue-clear-btn')?.addEventListener('click', async () => {
      try {
        await apiRequest('POST', '/queue/clear', {});
        state.editingQueueId = null;
        state.editDraft = null;
        showToast('Queue cleared.');
        await pollStateOnce(true);
      } catch (e) {
        showToast(e.message);
      }
    });

    const handleQuickAdd = async () => {
      const input = $('queue-quick-url');
      if (!input) return;
      const parsed = parseUrls(input.value.replace(/\s+/g, '\n'));
      if (!parsed.valid.length) {
        showToast('Paste at least one valid HTTP/HTTPS link.');
        return;
      }
      try {
        const payload = await buildPayloadWithCookies(state.dl, parsed.valid);
        const res = await apiRequest('POST', '/queue/add', payload);
        input.value = '';
        showToast(`Added ${res.count || parsed.valid.length} item(s) to Queue.`);
        await pollStateOnce(true);
      } catch (e) {
        showToast(e.message);
      }
    };
    $('queue-quick-add')?.addEventListener('click', handleQuickAdd);
    $('queue-quick-url')?.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') handleQuickAdd();
    });

    // Concurrency steppers (both Queue & Settings)
    $('q-dl-minus')?.addEventListener('click', () => adjustConcurrency('dl', state.app.maxConcurrent - 1));
    $('q-dl-plus')?.addEventListener('click', () => adjustConcurrency('dl', state.app.maxConcurrent + 1));
    $('q-dl-num')?.addEventListener('change', (e) => adjustConcurrency('dl', e.target.value));
    $('q-pp-minus')?.addEventListener('click', () => adjustConcurrency('pp', state.app.maxConcurrentProcessing - 1));
    $('q-pp-plus')?.addEventListener('click', () => adjustConcurrency('pp', state.app.maxConcurrentProcessing + 1));
    $('q-pp-num')?.addEventListener('change', (e) => adjustConcurrency('pp', e.target.value));

    $('s-dl-minus')?.addEventListener('click', () => adjustConcurrency('dl', state.app.maxConcurrent - 1));
    $('s-dl-plus')?.addEventListener('click', () => adjustConcurrency('dl', state.app.maxConcurrent + 1));
    $('s-dl-num')?.addEventListener('change', (e) => adjustConcurrency('dl', e.target.value));
    $('s-pp-minus')?.addEventListener('click', () => adjustConcurrency('pp', state.app.maxConcurrentProcessing - 1));
    $('s-pp-plus')?.addEventListener('click', () => adjustConcurrency('pp', state.app.maxConcurrentProcessing + 1));
    $('s-pp-num')?.addEventListener('change', (e) => adjustConcurrency('pp', e.target.value));

    document.querySelectorAll('[data-maxdl]').forEach((b) => {
      b.addEventListener('click', () => adjustConcurrency('dl', b.dataset.maxdl));
    });
    document.querySelectorAll('[data-maxpp]').forEach((b) => {
      b.addEventListener('click', () => adjustConcurrency('pp', b.dataset.maxpp));
    });

    // Active tab actions
    $('stop-all-btn')?.addEventListener('click', async () => {
      try {
        await apiRequest('POST', '/jobs/cancel-all', {});
        showToast('Stopping all active downloads…');
        await pollStateOnce(true);
      } catch (e) {
        showToast(e.message);
      }
    });

    // Finished tab actions
    document.querySelectorAll('#finished-filters [data-filter]').forEach((btn) => {
      btn.addEventListener('click', () => {
        state.finishedFilter = btn.dataset.filter;
        persistLocalSnapshot();
        renderFinishedTab(true);
      });
    });

    $('finished-search')?.addEventListener('input', (e) => {
      state.finishedSearch = e.target.value;
      renderFinishedTab(true);
    });
    $('finished-sort')?.addEventListener('change', (e) => {
      state.finishedSort = e.target.value;
      renderFinishedTab(true);
    });

    $('clear-finished-btn')?.addEventListener('click', async () => {
      try {
        await apiRequest('POST', '/jobs/clear-completed', {});
        showToast('Cleared finished downloads list.');
        await pollStateOnce(true);
      } catch (e) {
        showToast(e.message);
      }
    });

    $('resume-stopped-btn')?.addEventListener('click', async () => {
      try {
        const res = await apiRequest('POST', '/jobs/rerun', { status: 'stopped' });
        showToast(`Resumed ${res.count || 0} stopped download(s).`);
        await pollStateOnce(true);
        scheduleNextPoll();
      } catch (e) {
        showToast(e.message);
      }
    });

    $('redownload-failed-btn')?.addEventListener('click', async () => {
      try {
        const res = await apiRequest('POST', '/jobs/rerun', { status: 'failed' });
        showToast(`Redownloading ${res.count || 0} failed download(s).`);
        await pollStateOnce(true);
        scheduleNextPoll();
      } catch (e) {
        showToast(e.message);
      }
    });

    $('delete-filtered-btn')?.addEventListener('click', async () => {
      try {
        const res = await apiRequest('POST', '/jobs/delete-files', { status: state.finishedFilter });
        showToast(`Removed ${res.jobs_removed || 0} item(s) and moved ${res.files_deleted || 0} file(s) to the Recycle Bin.`);
        await pollStateOnce(true);
      } catch (e) {
        showToast(e.message);
      }
    });

    // App settings controls
    const setSyncMode = async (synced) => {
      if (state.syncSettings === synced) return;
      state.syncSettings = synced;
      syncAppSettingsControls();
      persistLocalSnapshot();
      if (!state.connected) {
        showToast(synced ? 'Will sync settings once connected.' : 'Using separate extension settings.');
        return;
      }
      try {
        // Persist current extension settings before switching mode
        await apiRequest('POST', '/app-settings?scope=extension', state.app);
        await apiRequest('POST', '/preferences?scope=extension', {
          settings: state.dl,
          urls: state.urlsText,
          recent: state.recentFolders,
          ui: { advancedOpen: state.advancedOpen },
          client: state.clientId,
          sequence: ++state.prefSeq,
        });
        await apiRequest('POST', '/sync-mode', { syncSettings: synced, source: 'extension' });
        await pollStateOnce(true);
        showToast(
          synced
            ? 'Settings are now synced between Extension and Desktop App.'
            : 'Extension now uses its own separate settings profile.'
        );
      } catch (e) {
        showToast(e.message);
      }
    };
    $('sync-mode-synced')?.addEventListener('click', () => setSyncMode(true));
    $('sync-mode-separate')?.addEventListener('click', () => setSyncMode(false));

    $('reset-app-settings')?.addEventListener('click', () => {
      applyAppSettings({ ...DEFAULT_APP_SETTINGS }, true);
      showToast('App settings reset to defaults.');
    });

    $('set-font-size')?.addEventListener('input', (e) => {
      applyAppSettings({ ...state.app, fontSize: Number(e.target.value) }, true);
    });
    document.querySelectorAll('#font-presets [data-fs]').forEach((b) => {
      b.addEventListener('click', () => applyAppSettings({ ...state.app, fontSize: Number(b.dataset.fs) }, true));
    });

    $('set-ui-scale')?.addEventListener('input', (e) => {
      applyAppSettings({ ...state.app, uiScale: Number(e.target.value) }, true);
    });
    document.querySelectorAll('#scale-presets [data-sc]').forEach((b) => {
      b.addEventListener('click', () => applyAppSettings({ ...state.app, uiScale: Number(b.dataset.sc) }, true));
    });

    document.querySelectorAll('#density-presets [data-density]').forEach((b) => {
      b.addEventListener('click', () => applyAppSettings({ ...state.app, density: b.dataset.density }, true));
    });

    $('set-auto-switch')?.addEventListener('change', (e) => {
      applyAppSettings({ ...state.app, autoSwitchToActive: e.target.checked }, true);
    });
    $('set-keep-bg')?.addEventListener('change', (e) => {
      applyAppSettings({ ...state.app, keepRunningInBackground: e.target.checked }, true);
    });

    $('set-notifications')?.addEventListener('change', (e) => {
      applyAppSettings({ ...state.app, notifications: e.target.checked }, true);
    });
    $('set-speed-limit')?.addEventListener('change', (e) => {
      applyAppSettings({ ...state.app, speedLimitMb: e.target.value }, true);
      e.target.value = String(state.app.speedLimitMb);
    });
    $('set-auto-retries')?.addEventListener('change', (e) => {
      applyAppSettings({ ...state.app, autoRetries: e.target.value }, true);
      e.target.value = String(state.app.autoRetries);
    });

    // Setup controls
    $('refresh-setup')?.addEventListener('click', () => establishConnection());
    $('ytdlp-update')?.addEventListener('click', async () => {
      try {
        await apiRequest('POST', '/ytdlp/update', {});
      } catch (e) {
        showToast(e.message);
      }
      await pollStateOnce(false);
    });
    $('connect-manual')?.addEventListener('click', async () => {
      const k = ($('connectionKey')?.value || '').trim();
      if (!k) {
        showToast('Paste a connection key first.');
        return;
      }
      state.manualKey = k;
      persistLocalSnapshot();
      const ok = await establishConnection(k);
      showToast(ok ? 'Connected to yt-dlp Studio.' : 'Could not connect with that key.');
    });
    $('forget-key')?.addEventListener('click', () => {
      state.manualKey = '';
      if ($('connectionKey')) $('connectionKey').value = '';
      persistLocalSnapshot();
      showToast('Saved manual key cleared.');
    });

    // Resume Conflict Modal
    $('conflict-cancel-btn')?.addEventListener('click', closeConflictModal);
    $('conflict-queue-btn')?.addEventListener('click', async () => {
      if (!state.conflictJob) return;
      const jid = state.conflictJob.job_id;
      closeConflictModal();
      try {
        await apiRequest('POST', '/jobs/move-to-queue', { job_id: jid });
        showToast('Moved to Queue.');
        await pollStateOnce(true);
      } catch (e) {
        showToast(e.message);
      }
    });
    $('conflict-swap-btn')?.addEventListener('click', async () => {
      if (!state.conflictJob) return;
      const jid = state.conflictJob.job_id;
      closeConflictModal();
      try {
        await apiRequest('POST', '/jobs/swap-and-start', { job_id: jid });
        showToast('Started download and moved previous active download to front of Queue.');
        await pollStateOnce(true);
        scheduleNextPoll();
        if (state.app.autoSwitchToActive) switchTab('active');
      } catch (e) {
        showToast(e.message);
      }
    });

    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'hidden') {
        flushPendingSettingsOnClose();
      }
    });

    window.addEventListener('pagehide', () => {
      flushPendingSettingsOnClose();
      if (state.connected) {
        apiRequest('POST', '/native/release', { client: state.clientId }, { keepalive: true }).catch(() => {});
      }
    });
  }

  // ---------- Boot ----------
  async function init() {
    renderThemeGrid();
    renderViewSwitchers();
    bindEvents();

    const saved = await storageGet();
    if (typeof saved.syncSettings === 'boolean') state.syncSettings = saved.syncSettings;
    if (saved.dl) state.dl = sanitizeDownloadSettings(saved.dl);
    if (saved.app) applyAppSettings(saved.app, false);
    else applyAppSettings(DEFAULT_APP_SETTINGS, false);
    if (typeof saved.urlsText === 'string') state.urlsText = saved.urlsText;
    if (Array.isArray(saved.recentFolders)) state.recentFolders = saved.recentFolders.slice(0, 5);
    if (typeof saved.finishedFilter === 'string') state.finishedFilter = saved.finishedFilter;
    if (typeof saved.autoCapture === 'boolean') state.autoCapture = saved.autoCapture;
    if (typeof saved.autoCopyUrl === 'boolean') state.autoCopyUrl = saved.autoCopyUrl;
    if (typeof saved.advancedOpen === 'boolean') state.advancedOpen = saved.advancedOpen;
    if (typeof saved.manualKey === 'string') {
      state.manualKey = saved.manualKey;
      if ($('connectionKey')) $('connectionKey').value = saved.manualKey;
    }
    if (saved.port) state.port = Number(saved.port) || 9876;

    syncDownloaderControlsFromState();
    renderCommandPreview();
    renderBottomBar();
    renderSetupTab();

    if (state.autoCapture && !state.urlsText.trim()) {
      captureCurrentTabUrl(false);
    }

    await establishConnection();
    await showRightClickError();
  }

  // The background worker has no window, so it leaves the reason for a failed right-click download here.
  async function showRightClickError() {
    if (typeof chrome === 'undefined' || !chrome.storage?.session) return;
    const { rightClickError } = await chrome.storage.session.get('rightClickError');
    if (!rightClickError) return;
    await chrome.storage.session.remove('rightClickError');
    await chrome.action.setBadgeText({ text: '' });
    await chrome.action.setTitle({ title: chrome.runtime.getManifest().action.default_title });
    showToast(rightClickError);
  }

  init();
})();
