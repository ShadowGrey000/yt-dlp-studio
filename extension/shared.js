// Used by both the popup and the background worker.
const StudioShared = (() => {
  'use strict';

  const NATIVE_HOST = 'com.ytdlp.studio';
  const DEFAULT_PORT = 9876;
  const STORAGE_KEY = 'ytdlp-studio-ext-v4';
  const NATIVE_TIMEOUT_MS = 8500;

  const DEFAULT_DOWNLOAD_SETTINGS = {
    downloadMode: 'video-audio',
    playlistMode: 'no-playlist',
    playlistItems: '',
    resolution: 'best',
    videoContainer: 'default',
    compatible: false,
    audioFormat: 'mp3',
    audioQuality: 'default',
    directory: '',
    outputTemplate: '',
    thumbnail: false,
    metadata: false,
    chapters: false,
    subtitles: false,
    sponsorblock: false,
    subtitleLang: 'en.*,en',
    clipStart: '',
    clipEnd: '',
    cookiesBrowser: 'none',
    shell: 'powershell',
    execMode: 'yt-dlp',
    youtubeSupport: true,
    sponsorCategories: 'sponsor',
    splitChapters: false,
    skipDownloaded: false,
    extraArgs: '',
  };

  // Same list and order as SPONSOR_CATEGORIES in src/model.rs.
  const SPONSOR_CATEGORIES = [
    ['sponsor', 'Sponsors'],
    ['selfpromo', 'Self-promotion'],
    ['interaction', 'Like & subscribe reminders'],
    ['intro', 'Intros'],
    ['outro', 'End cards & credits'],
    ['preview', 'Previews & recaps'],
    ['hook', 'Hooks & greetings'],
    ['filler', 'Off-topic filler'],
    ['music_offtopic', 'Non-music parts of music videos'],
  ];

  function sanitizeDownloadSettings(raw) {
    const s = { ...DEFAULT_DOWNLOAD_SETTINGS, ...(raw || {}) };
    if (!['video-audio', 'video-only', 'audio-only'].includes(s.downloadMode)) s.downloadMode = 'video-audio';
    if (!['no-playlist', 'yes-playlist', 'default'].includes(s.playlistMode)) s.playlistMode = 'no-playlist';
    if (!['best', '2160', '1440', '1080', '720', '480', '360'].includes(s.resolution)) s.resolution = 'best';
    if (!['default', 'mp4', 'mkv', 'webm'].includes(s.videoContainer)) s.videoContainer = 'default';
    if (!['mp3', 'm4a', 'opus', 'flac', 'wav', 'aac', 'vorbis', 'alac', 'best'].includes(s.audioFormat)) s.audioFormat = 'mp3';
    if (!['default', '0', '320K', '192K', '128K'].includes(s.audioQuality)) s.audioQuality = 'default';
    if (!['none', 'extension', 'chrome', 'edge', 'firefox', 'brave'].includes(s.cookiesBrowser)) s.cookiesBrowser = 'none';
    if (!['powershell', 'cmd'].includes(s.shell)) s.shell = 'powershell';
    if (!['yt-dlp', 'python'].includes(s.execMode)) s.execMode = 'yt-dlp';
    s.compatible = !!s.compatible;
    s.thumbnail = !!s.thumbnail;
    s.metadata = !!s.metadata;
    s.chapters = !!s.chapters;
    s.subtitles = !!s.subtitles;
    s.sponsorblock = !!s.sponsorblock;
    s.youtubeSupport = s.youtubeSupport !== false;
    const chosen = String(s.sponsorCategories).split(',').map((c) => c.trim());
    s.sponsorCategories = SPONSOR_CATEGORIES.map(([id]) => id).filter((id) => chosen.includes(id)).join(',') || 'sponsor';
    s.splitChapters = !!s.splitChapters;
    s.skipDownloaded = !!s.skipDownloaded;
    s.extraArgs = String(s.extraArgs || '');
    return s;
  }

  // ---------- Connection ----------
  // Resolves to { key, port, nativePort }, or to { error } if the desktop app cannot be reached. Closing nativePort
  // tells the app that this client is gone.
  function connectNativeHost() {
    return new Promise((resolve) => {
      if (typeof chrome === 'undefined' || !chrome.runtime?.connectNative) {
        resolve({ error: '' });
        return;
      }
      let nativePort;
      const fail = (error) => {
        clearTimeout(timer);
        resolve({ error });
      };
      const timer = setTimeout(() => fail('Timed out waiting for background host.'), NATIVE_TIMEOUT_MS);
      try {
        nativePort = chrome.runtime.connectNative(NATIVE_HOST);
      } catch (err) {
        fail(err.message);
        return;
      }
      nativePort.onMessage.addListener((msg) => {
        if (!msg?.ok || !msg.key) {
          fail(msg?.error || 'Native host rejected connection.');
          return;
        }
        clearTimeout(timer);
        resolve({ key: msg.key, port: Number(msg.port) || DEFAULT_PORT, nativePort });
      });
      nativePort.onDisconnect.addListener(() => fail(chrome.runtime.lastError?.message || 'The background host closed.'));
      nativePort.postMessage({ type: 'connect' });
    });
  }

  async function apiRequest(connection, method, path, body, opts = {}) {
    const headers = {};
    if (connection.key) headers['X-YTDLP-Token'] = connection.key;
    if (body !== undefined) headers['Content-Type'] = 'application/json';
    const resp = await fetch(`http://127.0.0.1:${connection.port}${path}`, {
      method,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      keepalive: !!opts.keepalive,
    });
    let data = {};
    try {
      data = await resp.json();
    } catch (_) {}
    if (!resp.ok) {
      const err = new Error(data.error || `Request failed (${resp.status})`);
      err.status = resp.status;
      err.data = data;
      throw err;
    }
    return data;
  }

  // ---------- Payloads and Cookies ----------
  function usesExtensionCookies(settings) {
    return ['extension', 'chrome', 'edge'].includes(settings.cookiesBrowser);
  }

  function buildPayload(settings, urls) {
    return {
      ...settings,
      urls,
    };
  }

  function queryChromeCookies(details) {
    return new Promise((resolve) => {
      try {
        if (typeof chrome === 'undefined' || !chrome.cookies || !chrome.cookies.getAll) {
          resolve([]);
          return;
        }
        chrome.cookies.getAll(details, (list) => {
          if (chrome.runtime && chrome.runtime.lastError) {
            resolve([]);
            return;
          }
          resolve(Array.isArray(list) ? list : []);
        });
      } catch (_) {
        resolve([]);
      }
    });
  }

  // The site a host belongs to, for the cookies of its other subdomains. Browsers refuse cookies for shared endings
  // such as co.uk, so the shortest domain that has one is the site itself. Cutting the name to two parts is not safe.
  function siteOf(host, cookies) {
    const parents = cookies
      .map((c) => String(c?.domain || '').replace(/^\./, '').toLowerCase())
      .filter((domain) => domain && (host === domain || host.endsWith(`.${domain}`)));
    return parents.sort((a, b) => a.length - b.length)[0] || host;
  }

  async function exportCookiesForUrls(urls) {
    if (typeof chrome === 'undefined' || !chrome.cookies || !chrome.cookies.getAll) return '';
    const seen = new Map();
    const queries = [];
    const originsQueried = new Set();
    const domainsQueried = new Set();

    for (const rawUrl of urls || []) {
      try {
        const u = new URL(rawUrl);
        const host = u.hostname.toLowerCase();
        if (!originsQueried.has(u.origin)) {
          originsQueried.add(u.origin);
          const own = await queryChromeCookies({ url: rawUrl });
          queries.push(own);
          const site = siteOf(host, own);
          if (site && !domainsQueried.has(site)) {
            domainsQueried.add(site);
            queries.push(queryChromeCookies({ domain: site }));
          }
        }
        if (host.includes('youtube.com') || host === 'youtu.be') {
          if (!domainsQueried.has('youtube.com')) {
            domainsQueried.add('youtube.com');
            queries.push(queryChromeCookies({ domain: 'youtube.com' }));
          }
          if (!domainsQueried.has('google.com')) {
            domainsQueried.add('google.com');
            queries.push(queryChromeCookies({ domain: 'google.com' }));
          }
        }
      } catch (_) {}
    }

    const batches = await Promise.all(queries);
    for (const list of batches) {
      for (const c of list) {
        if (!c || !c.domain || !c.name) continue;
        const key = `${c.domain}|${c.path || '/'}|${c.name}`;
        seen.set(key, c);
      }
    }
    if (seen.size === 0) return '';

    const lines = ['# Netscape HTTP Cookie File'];
    for (const c of seen.values()) {
      const domain = c.domain.startsWith('.') ? c.domain : (c.hostOnly ? c.domain : `.${c.domain}`);
      const includeSub = domain.startsWith('.') ? 'TRUE' : 'FALSE';
      const path = c.path || '/';
      const secure = c.secure ? 'TRUE' : 'FALSE';
      const expiry = c.expirationDate ? Math.floor(c.expirationDate) : 0;
      const name = String(c.name).replace(/[\t\r\n]/g, '');
      const value = String(c.value || '').replace(/[\t\r\n]/g, '');
      lines.push(`${domain}\t${includeSub}\t${path}\t${secure}\t${expiry}\t${name}\t${value}`);
    }
    return lines.join('\n') + '\n';
  }

  async function buildPayloadWithCookies(settings, urls) {
    const payload = buildPayload(settings, urls);
    if (usesExtensionCookies(settings)) {
      const txt = await exportCookiesForUrls(urls);
      if (txt) {
        payload.cookiesTxt = txt;
      }
    }
    return payload;
  }

  return {
    DEFAULT_DOWNLOAD_SETTINGS,
    DEFAULT_PORT,
    SPONSOR_CATEGORIES,
    STORAGE_KEY,
    apiRequest,
    buildPayloadWithCookies,
    connectNativeHost,
    exportCookiesForUrls,
    sanitizeDownloadSettings,
    usesExtensionCookies,
  };
})();
