/* @xterm/xterm 5.6.0-beta.136, bundled under the MIT license in LICENSE-xterm.txt. */
'use strict';
const bridge = window.webkit.messageHandlers.terminal;
const report = (type, value) => bridge.postMessage({type, value});
const terminal = new Terminal({
  cols: 100, rows: 30, cursorBlink: !matchMedia('(prefers-reduced-motion: reduce)').matches,
  cursorStyle: 'bar', cursorInactiveStyle: 'outline', cursorWidth: 2, scrollback: 5000,
  // WKWebView's macOS IME commits text through beforeinput/input. xterm's
  // screen-reader input path skips those events, which drops Chinese punctuation
  // and candidate digits before the following key event arrives.
  screenReaderMode: false,
  fontFamily: 'Menlo, Monaco, monospace', fontSize: 18, lineHeight: 1.2,
  theme: {
    background: '#0b100e', foreground: '#d8e4dc', cursor: '#b5ff69', cursorAccent: '#0b100e',
    selectionBackground: '#384738', black: '#343d37', brightBlack: '#819084',
    red: '#ff7d78', brightRed: '#ffa29c', green: '#a6e773', brightGreen: '#b5ff69',
    yellow: '#e9c573', brightYellow: '#ffe29b', blue: '#87b9e1', brightBlue: '#a1d6ff',
    magenta: '#cfa6d8', brightMagenta: '#e6c2ed', cyan: '#7dd5cb', brightCyan: '#a5e8df',
    white: '#d8e4dc', brightWhite: '#f2f9f3'
  }
});
const screen = document.getElementById('screen');
terminal.open(screen);
// macOS Chinese input in WKWebView can commit text before the matching keydown.
// xterm's internal dedupe flag otherwise still reflects the previous key and drops
// the first full-width punctuation mark or candidate digit. Capture beforeinput on
// the host so this runs before xterm's textarea input handler. The private field is
// guarded because it belongs to the pinned xterm build bundled with this app.
screen.addEventListener('beforeinput', event => {
  if (event.inputType !== 'insertText' || !event.data) return;
  const core = terminal._core;
  if (core && Object.prototype.hasOwnProperty.call(core, '_keyDownSeen')) {
    core._keyDownSeen = false;
  }
}, true);
terminal.onData(data => report('input', data));
// A local edit invalidates any pending remote submission or response capture.
let localRevision = 0, hasDraft = false, observeEdit = false;
function localEdit(draft) {
  hasDraft = draft;
  localRevision++;
  if (observeEdit) report('local-edit', localRevision);
  observeEdit = false;
}
terminal.onKey(({key}) => localEdit(key !== '\r' && key !== '\x03'));
screen.addEventListener('beforeinput', event => {
  if (event.data) localEdit(true);
}, true);
screen.addEventListener('paste', () => localEdit(true), true);
terminal.onTitleChange(title => report('title', title.slice(0, title.startsWith('NW-AGY:') ? 4096 : 240)));
terminal.parser.registerOscHandler(7577, value => {
  if (value.length <= 2048) report('kimi-resume', value);
  return true;
});
terminal.parser.registerOscHandler(7501, value => {
  if (value.length <= 4096) report('program-status', value);
  return true;
});
terminal.parser.registerOscHandler(9, value => {
  const progress = /^4;([0-4])(?:;(\d{0,3}))?$/.exec(value);
  if (!progress || Number(progress[2] || 0) > 100) return false;
  report('progress-state', Number(progress[1]));
  return true;
});
terminal.onBinary(data => report('binary', btoa(data)));
terminal.onResize(size => report('resize', [size.cols, size.rows]));
terminal.parser.registerOscHandler(777, value => {
  if (value.startsWith('ST;') && value.length < 64) report('shell-activity', value.slice(3));
  if (value.startsWith('WB;')) report('command', value.slice(3));
  return true;
});
let previous = '', timer = null;
function preview() {
  timer = null;
  const buffer = terminal.buffer.active;
  let lines = [];
  for (let i = buffer.baseY + Math.min(terminal.rows-1,buffer.cursorY); i >= Math.max(0,buffer.baseY-20) && lines.length < 6; i--) {
    const line = buffer.getLine(i)?.translateToString(true).trimEnd();
    if (line) lines.unshift(line.slice(0,300));
  }
  const text = lines.join('\n');
  if (text !== previous) { previous = text; report('preview', text); }
}
function schedulePreview() { if (timer === null) timer = setTimeout(preview, 160); }
function fit() {
  const element = screen.querySelector('.xterm-screen');
  if (!element || !screen.clientWidth || !screen.clientHeight) return;
  const bounds = element.getBoundingClientRect();
  if (!(bounds.width > 0 && bounds.height > 0)) return;
  const colWidth = bounds.width / terminal.cols;
  const rowHeight = bounds.height / terminal.rows;
  const cols = Math.max(2,Math.min(1000,Math.floor((screen.clientWidth-12)/colWidth)));
  const rows = Math.max(1,Math.min(500,Math.floor(screen.clientHeight/rowHeight)));
  if (cols !== terminal.cols || rows !== terminal.rows) terminal.resize(cols,rows);
}
window.writeOutput = base64 => {
  const string = atob(base64);
  const bytes = Uint8Array.from(string, ch => ch.charCodeAt(0));
  terminal.write(bytes, () => { schedulePreview(); report('drained', true); });
};
window.focusTerminal = () => terminal.focus();
window.setTypography = (family, size, spacing) => {
  const fallback = 'Menlo, Monaco, monospace';
  terminal.options.fontFamily = family ? JSON.stringify(family) + ', ' + fallback : fallback;
  terminal.options.fontSize = size;
  terminal.options.lineHeight = spacing;
  requestAnimationFrame(fit);
};
function pasteText(value, submitted) {
  const text = terminal.modes.bracketedPasteMode ? value : value.replace(/[\r\n\t]+/g, ' ');
  terminal.paste(text);
  if (submitted) report('input','\r');
}
window.stageText = (value, submitted) => {
  localEdit(!submitted);
  pasteText(value, submitted);
};
window.agentFrame = () => {
  observeEdit = true;
  const buffer = terminal.buffer.active, lines = [];
  const end = buffer.baseY + terminal.rows;
  for (let i = Math.max(0, end - 120); i < end; i++) {
    const text = buffer.getLine(i)?.translateToString(true).trim();
    if (text) lines.push(text.slice(0, 512));
  }
  return { lines, hasDraft, localRevision };
};
window.submitAgentText = (value, revision) => {
  if (hasDraft || localRevision !== revision) return false;
  pasteText(value, true);
  return true;
};
new ResizeObserver(fit).observe(screen);
requestAnimationFrame(fit);
terminal.focus();
report('ready',true);
