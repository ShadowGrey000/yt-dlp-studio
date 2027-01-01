// Adds "Download with yt-dlp Studio" to the right-click menu.
importScripts('shared.js');

const MENU_ID = 'download';
const MEDIA_FILE = /\.(?:mp4|m4v|webm|mkv|mov|mp3|m4a|ogg|opus|flac|wav|aac|m3u8|mpd)$/i;

chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.create({
    id: MENU_ID,
    title: 'Download with yt-dlp Studio',
    contexts: ['link', 'page', 'video', 'audio'],
    documentUrlPatterns: ['http://*/*', 'https://*/*'],
  });
});

chrome.contextMenus.onClicked.addListener((info) => {
  if (info.menuItemId === MENU_ID) download(linkFrom(info));
});

function linkFrom(info) {
  if (info.linkUrl) return info.linkUrl;
  // Players usually load a temporary address that only works on the page itself, so use the page or the embedded
  // player instead, unless the media is a plain file.
  if (info.mediaType) return isMediaFile(info.srcUrl) ? info.srcUrl : info.frameUrl || info.pageUrl;
  return info.pageUrl;
}

function isMediaFile(src) {
  return /^https?:/i.test(src || '') && MEDIA_FILE.test(new URL(src).pathname);
}

async function download(url) {
  let nativePort;
  try {
    if (!/^https?:/i.test(url)) throw new Error('This link cannot be downloaded.');
    await showBadge('…', '#4b5563', 'Sending to yt-dlp Studio…');
    const connection = await connect();
    nativePort = connection.nativePort;

    const saved = await StudioShared.apiRequest(connection, 'GET', '/preferences?scope=extension');
    // These were entered for another link.
    const settings = StudioShared.sanitizeDownloadSettings({ ...saved.settings, clipStart: '', clipEnd: '', playlistItems: '' });
    const payload = await StudioShared.buildPayloadWithCookies(settings, [url]);
    const result = await StudioShared.apiRequest(connection, 'POST', '/start-batch', payload);

    await chrome.storage.session.remove('rightClickError');
    await showBadge(result.started ? '✓' : '+', '#15803d', result.started ? 'Download started' : 'Added to the queue');
  } catch (err) {
    await chrome.storage.session.set({ rightClickError: err.message });
    await showBadge('!', '#b91c1c', err.message);
  } finally {
    nativePort?.disconnect();
  }
}

async function connect() {
  const connection = await StudioShared.connectNativeHost();
  if (connection.key) return connection;
  const stored = (await chrome.storage.local.get(StudioShared.STORAGE_KEY))[StudioShared.STORAGE_KEY];
  if (stored?.manualKey) return { key: stored.manualKey, port: stored.port || StudioShared.DEFAULT_PORT };
  throw new Error('yt-dlp Studio is not connected. Open the desktop app, then Setup & Extension, and connect this browser.');
}

// A success badge goes away by itself. An error stays until the popup has shown it.
async function showBadge(text, color, title) {
  await chrome.action.setBadgeBackgroundColor({ color });
  await chrome.action.setBadgeText({ text });
  await chrome.action.setTitle({ title });
  if (text !== '✓' && text !== '+') return;
  setTimeout(async () => {
    if ((await chrome.action.getBadgeText({})) !== text) return;
    await chrome.action.setBadgeText({ text: '' });
    await chrome.action.setTitle({ title: chrome.runtime.getManifest().action.default_title });
  }, 4000);
}
