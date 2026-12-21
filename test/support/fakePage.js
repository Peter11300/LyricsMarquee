'use strict';

// Just enough of a web page to run a window's real script file and look at its texts and buttons.

const fs = require('node:fs');
const vm = require('node:vm');

class Element {
  constructor() {
    const classes = new Set();
    this.children = [];
    this.dataset = {};
    this.style = { setProperty() {} };
    this.listeners = {};
    this.textContent = '';
    this.disabled = false;
    this.classList = {
      add: (name) => classes.add(name),
      remove: (name) => classes.delete(name),
      contains: (name) => classes.has(name),
      toggle: (name, on = !classes.has(name)) => (on ? classes.add(name) : classes.delete(name))
    };
  }
  addEventListener(type, listener) { this.listeners[type] = listener; }
  appendChild(child) { this.children.push(child); }
  querySelector() { return new Element(); }
  querySelectorAll() { return []; }
  getBoundingClientRect() { return { width: 0, height: 0 }; }
}

/** @returns {{ byId: (id: string) => Element }} the page after its script ran; `api` stands in for window.lyricsAPI */
function runPage(scriptFile, api) {
  const elements = {};
  const byId = (id) => (elements[id] ??= new Element());
  const window = {
    document: { getElementById: byId, querySelector: () => new Element(), querySelectorAll: () => [], createElement: () => new Element(), documentElement: new Element(), body: new Element() },
    lyricsAPI: new Proxy(api, { get: (own, name) => own[name] || (() => {}) }),
    addEventListener() {},
    renderAppearanceSection() {},
    location: { search: '' },
    ResizeObserver: class { observe() {} },
    URLSearchParams,
    setTimeout,
    clearTimeout
  };
  window.window = window;
  vm.runInNewContext(fs.readFileSync(scriptFile, 'utf8'), window, scriptFile);
  return { byId };
}

module.exports = { runPage };
