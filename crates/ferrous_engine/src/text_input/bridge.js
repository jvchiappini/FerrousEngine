(function () {
  if (window.__ferrousTextInput) return;
  var NAV_KEYS = { ArrowUp: "up", ArrowDown: "down", Home: "home", End: "end", PageUp: "pageup", PageDown: "pagedown" };
  var HISTORY_LIMIT = 1024;
  var DEAD_MARKS = { "\u00b4": true, "`": true, "^": true, "\u00a8": true, "~": true, "\u00b8": true };
  var state = {
    installed: false, emit: null, el: null, config: null,
    composing: false, suppress: false, shiftEnter: false, allowLineBreak: false,
    lastValue: "", lastStart: 0, lastEnd: 0, history: [],
    composeBase: null, beforeInput: null, scrollX: 0, scrollY: 0,
  };
  function emit(type, extra) {
    if (typeof state.emit !== "function") return;
    var payload = { type: type };
    if (extra) {
      for (var key in extra) payload[key] = extra[key];
    }
    try {
      state.emit(JSON.stringify(payload));
    } catch (_) {
      /* ignore host errors */
    }
  }
  function ensureElement() {
    if (state.el) return state.el;
    var el = document.createElement("textarea");
    el.id = "__ferrous_text_input";
    el.setAttribute("aria-label", "Text input");
    el.setAttribute("autocomplete", "off");
    el.setAttribute("autocorrect", "on");
    el.setAttribute("autocapitalize", "sentences");
    el.setAttribute("spellcheck", "true");
    el.setAttribute("rows", "1");
    el.setAttribute("wrap", "off");
    el.wrap = "off";
    var styles = {
      position: "fixed", left: "0", top: "0", width: "2px", height: "20px",
      padding: "0", margin: "0", border: "0", outline: "none",
      background: "transparent", color: "transparent", caretColor: "transparent",
      opacity: "0", fontSize: "16px", lineHeight: "16px", whiteSpace: "pre",
      wordWrap: "normal", overflowWrap: "normal", resize: "none",
      overflow: "hidden", pointerEvents: "none", zIndex: "2147483647",
      display: "none", transform: "translateZ(0)",
    };
    for (var prop in styles) el.style[prop] = styles[prop];
    document.body.appendChild(el);
    state.el = el;
    bindElement(el);
    return el;
  }
  function selection(el) {
    var len = el.value.length;
    var start = typeof el.selectionStart === "number" ? el.selectionStart : len;
    var end = typeof el.selectionEnd === "number" ? el.selectionEnd : start;
    return { start: Math.max(0, Math.min(len, start)), end: Math.max(0, Math.min(len, end)) };
  }
  function pushHistory(value, start, end) {
    var last = state.history.length ? state.history[state.history.length - 1] : null;
    if (last && last.value === value && last.start === start && last.end === end) return;
    state.history.push({ value: value, start: start, end: end });
    if (state.history.length > HISTORY_LIMIT) state.history.shift();
  }
  function updateLast() {
    var el = state.el;
    if (!el) return;
    var sel = selection(el);
    state.lastValue = el.value;
    state.lastStart = sel.start;
    state.lastEnd = sel.end;
  }
  function rememberCurrent() {
    pushHistory(state.lastValue, state.lastStart, state.lastEnd);
    updateLast();
  }
  function snapshot(composing) {
    var el = state.el;
    if (!el) return;
    rememberCurrent();
    var sel = selection(el);
    emit("snapshot", {
      value: el.value,
      start: sel.start,
      end: sel.end,
      composing: !!composing,
    });
  }
  function focusHidden(syncNow) {
    var el = state.el;
    if (!el || !state.config) return;
    state.scrollX = window.scrollX || 0;
    state.scrollY = window.scrollY || 0;
    try {
      el.focus({ preventScroll: true });
    } catch (_) {
      try { el.focus(); } catch (_e) {}
    }
    if (!syncNow) return;
    var x = state.scrollX;
    var y = state.scrollY;
    if ((window.scrollX || 0) !== x || (window.scrollY || 0) !== y) {
      window.scrollTo(x, y);
    }
  }
  function shouldSubmitEnter() {
    var cfg = state.config;
    if (!cfg) return false;
    return cfg.enter !== "enter";
  }
  function setValue(value) {
    var el = state.el;
    if (!el || el.value === value) return;
    state.suppress = true;
    el.value = value;
    state.suppress = false;
  }
  function setSelection(start, end) {
    var el = state.el;
    if (!el) return;
    try {
      el.setSelectionRange(start, end);
    } catch (_) {}
  }
  function revertLineBreak(value, start, end) {
    setValue(value);
    setSelection(start, end);
    updateLast();
  }
  function deadMarkPreedit(event) {
    if (!state.composing || !state.composeBase || (event && event.isComposing)) return false;
    if (((event && event.inputType) || "") !== "insertText") return false;
    var data = event.data;
    if (typeof data !== "string" || data.length === 0) return false;
    var base = state.composeBase;
    var prefix = base.value.slice(0, base.start);
    var suffix = base.value.slice(base.end);
    var previous = state.lastValue;
    if (previous.slice(0, prefix.length) !== prefix) return false;
    if (suffix && previous.slice(previous.length - suffix.length) !== suffix) return false;
    var end = suffix ? previous.length - suffix.length : previous.length;
    var preedit = previous.slice(prefix.length, end);
    if (preedit.length !== 1 || !DEAD_MARKS[preedit]) return false;
    setValue(prefix + data + suffix);
    var caret = prefix.length + data.length;
    setSelection(caret, caret);
    state.composing = false;
    state.composeBase = null;
    return true;
  }
  function isLineBreakInsertion(event, before) {
    var el = state.el;
    if (!el) return false;
    var type = (event && event.inputType) || "";
    if (type !== "insertLineBreak" && type !== "insertParagraph" && type !== "") {
      return false;
    }
    var beforeType = (before && before.type) || "";
    if (
      beforeType !== "insertLineBreak" &&
      beforeType !== "insertParagraph" &&
      beforeType !== ""
    ) {
      return false;
    }
    var prevValue = state.lastValue;
    var prevStart = state.lastStart;
    var prevEnd = state.lastEnd;
    var prefix = prevValue.slice(0, prevStart);
    var suffix = prevValue.slice(prevEnd);
    var expected = prefix + "\n" + suffix;
    if (el.value !== expected) return false;
    var caret = prevStart + 1;
    var sel = selection(el);
    return sel.start === caret && sel.end === caret;
  }
  function isLetter(key) {
    return typeof key === "string" && /^[a-z]$/i.test(key);
  }
  function isEditingLetter(key) {
    return /^[acvxzy]$/i.test(key);
  }
  function forwardKey(event) {
    var canvas = document.querySelector("canvas");
    if (!canvas) return;
    var copy;
    try {
      copy = new KeyboardEvent(event.type, {
        key: event.key,
        code: event.code,
        location: event.location,
        ctrlKey: event.ctrlKey,
        shiftKey: event.shiftKey,
        altKey: event.altKey,
        metaKey: event.metaKey,
        repeat: event.repeat,
        bubbles: true,
        cancelable: true,
      });
    } catch (_) {
      return;
    }
    canvas.dispatchEvent(copy);
  }
  function handleLineBreakBeforeInput(event, cfg) {
    var shift = !!event.shiftKey || state.shiftEnter;
    if (cfg.multiline && shift) {
      state.allowLineBreak = true;
      state.shiftEnter = false;
      return;
    }
    state.shiftEnter = false;
    if (shouldSubmitEnter()) {
      event.preventDefault();
      emit("submit", null);
    } else if (!cfg.multiline) {
      event.preventDefault();
    }
  }
  function handleEnterKeyDown(event, cfg) {
    if (shouldSubmitEnter()) {
      if (event.shiftKey && cfg.multiline) {
        state.shiftEnter = true;
        state.allowLineBreak = false;
        return;
      }
      event.preventDefault();
      emit("submit", null);
    } else if (!cfg.multiline) {
      event.preventDefault();
    }
  }
  function handleShortcutKeyDown(event) {
    if (event.key === "Escape") {
      event.preventDefault();
      emit("cancel", null);
      forwardKey(event);
      return true;
    }
    if (event.key === "Tab") {
      event.preventDefault();
      forwardKey(event);
      return true;
    }
    if (
      (event.ctrlKey || event.metaKey) &&
      !event.altKey &&
      isLetter(event.key) &&
      !isEditingLetter(event.key)
    ) {
      event.preventDefault();
      forwardKey(event);
      return true;
    }
    return false;
  }
  function bindElement(el) {
    el.addEventListener("compositionstart", function () {
      state.composing = true;
      var sel = selection(el);
      state.composeBase = { value: el.value, start: sel.start, end: sel.end };
      snapshot(true);
    });
    el.addEventListener("compositionupdate", function () {
      state.composing = true;
      snapshot(true);
    });
    el.addEventListener("compositionend", function () {
      state.composing = false;
      state.composeBase = null;
      snapshot(false);
    });
    el.addEventListener("input", function (event) {
      if (state.suppress) return;
      var before = state.beforeInput;
      state.beforeInput = null;
      if (deadMarkPreedit(event)) {
        snapshot(false);
        return;
      }
      var composing = event && event.isComposing ? true : state.composing;
      var cfg = state.config;
      if (!composing && cfg) {
        var allowLine = state.allowLineBreak || state.shiftEnter;
        state.allowLineBreak = false;
        state.shiftEnter = false;
        if (!allowLine && isLineBreakInsertion(event, before)) {
          if (shouldSubmitEnter()) {
            revertLineBreak(state.lastValue, state.lastStart, state.lastEnd);
            emit("submit", null);
            snapshot(false);
            return;
          }
          if (!cfg.multiline) {
            revertLineBreak(state.lastValue, state.lastStart, state.lastEnd);
            snapshot(false);
            return;
          }
        }
      }
      snapshot(composing);
    });
    el.addEventListener("beforeinput", function (event) {
      var type = event.inputType || "";
      state.beforeInput = { type: type, data: event.data || "" };
      if (!state.config || state.composing) return;
      if (type === "insertLineBreak" || type === "insertParagraph") {
        handleLineBreakBeforeInput(event, state.config);
      }
    });
    el.addEventListener("keydown", function (event) {
      if (!state.config) return;
      if (event.isComposing || event.keyCode === 229) return;
      var nav = NAV_KEYS[event.key];
      if (nav) {
        event.preventDefault();
        emit("navigate", { key: nav, shift: !!event.shiftKey });
        return;
      }
      if (handleShortcutKeyDown(event)) return;
      if (event.key !== "Enter") return;
      handleEnterKeyDown(event, state.config);
    });
    el.addEventListener("keyup", function (event) {
      if (!state.config) return;
      if (event.key === "Enter") state.shiftEnter = false;
      if (event.isComposing || event.keyCode === 229) return;
      if (event.key === "Escape" || event.key === "Tab") {
        forwardKey(event);
        return;
      }
      if (
        (event.ctrlKey || event.metaKey) &&
        !event.altKey &&
        isLetter(event.key) &&
        !isEditingLetter(event.key)
      ) {
        forwardKey(event);
      }
    });
    el.addEventListener("blur", function () {
      state.composing = false;
      state.composeBase = null;
    });
  }
  function eventPoint(event) {
    if (typeof event.clientX === "number" && typeof event.clientY === "number") {
      if (event.clientX !== 0 || event.clientY !== 0) {
        return { x: event.clientX, y: event.clientY };
      }
      if (event.pointerType !== "touch") return { x: event.clientX, y: event.clientY };
    }
    var touch = event.changedTouches && event.changedTouches[0];
    if (touch) return { x: touch.clientX, y: touch.clientY };
    return null;
  }
  function insideBounds(point) {
    var cfg = state.config;
    if (!cfg || !cfg.bounds) return false;
    var b = cfg.bounds;
    return (
      point.x >= b[0] &&
      point.y >= b[1] &&
      point.x <= b[0] + b[2] &&
      point.y <= b[1] + b[3]
    );
  }
  function onGesture(event) {
    var cfg = state.config;
    if (!cfg || !cfg.active) return;
    var point = eventPoint(event);
    if (!point || !insideBounds(point)) return;
    if (event.cancelable) event.preventDefault();
    var el = state.el;
    if (el && document.activeElement !== el) focusHidden(true);
  }
  function reportViewport() {
    var vv = window.visualViewport;
    var height = vv && vv.height ? vv.height : window.innerHeight;
    var top = vv && typeof vv.offsetTop === "number" ? vv.offsetTop : 0;
    emit("viewport", { height: height, offsetTop: top });
  }
  function isHistoricalValue(value) {
    for (var i = state.history.length - 1; i >= 0; i -= 1) {
      if (state.history[i].value === value) return true;
    }
    return false;
  }
  function isHistoricalSelection(value, start, end) {
    for (var i = state.history.length - 1; i >= 0; i -= 1) {
      var item = state.history[i];
      if (item.value === value && item.start === start && item.end === end) return true;
    }
    return false;
  }
  function applySyncedState(cfg, force) {
    var el = state.el;
    if (!el) return;
    if (force) {
      state.history.length = 0;
      setValue(cfg.value);
      setSelection(cfg.start, cfg.end);
      updateLast();
      return;
    }
    var current = selection(el);
    if (cfg.value !== el.value) {
      if (isHistoricalValue(cfg.value)) return;
      state.history.length = 0;
      setValue(cfg.value);
      setSelection(cfg.start, cfg.end);
      updateLast();
      return;
    }
    if (cfg.start !== current.start || cfg.end !== current.end) {
      if (isHistoricalSelection(cfg.value, cfg.start, cfg.end)) return;
      setSelection(cfg.start, cfg.end);
      state.history.length = 0;
      updateLast();
      return;
    }
    state.history.length = 0;
    updateLast();
  }
  function sync(session) {
    var el = ensureElement();
    if (!session || !session.active) {
      state.config = null;
      state.composing = false;
      state.history.length = 0;
      state.composeBase = null;
      state.beforeInput = null;
      state.shiftEnter = false;
      state.allowLineBreak = false;
      el.style.display = "none";
      try { el.blur(); } catch (_) {}
      return;
    }
    var cfg = {
      active: true,
      field: session.field,
      multiline: !!session.multiline,
      keyboard: session.keyboard || "text",
      enter: session.enter || "enter",
      value: session.value || "",
      start: session.start || 0,
      end: session.end || 0,
      cursor: session.cursor || [0, 0, 2, 20],
      focus: !!session.focus,
      bounds: Array.isArray(session.bounds) ? session.bounds : null,
    };
    var firstShow = !state.config || state.config.field !== cfg.field;
    state.config = cfg;
    el.style.display = "block";
    var cursor = cfg.cursor;
    el.style.left = Math.round(cursor[0]) + "px";
    el.style.top = Math.round(cursor[1]) + "px";
    el.style.width = Math.max(2, Math.round(cursor[2])) + "px";
    el.style.height = Math.max(20, Math.round(cursor[3])) + "px";
    el.setAttribute("inputmode", cfg.keyboard);
    el.setAttribute("enterkeyhint", cfg.enter);
    el.setAttribute(
      "autocapitalize",
      cfg.keyboard === "text" ? "sentences" : "none"
    );
    if (cfg.multiline) el.removeAttribute("maxlength");
    if (firstShow) {
      state.composing = false;
      state.composeBase = null;
      state.shiftEnter = false;
      state.allowLineBreak = false;
    }
    if (!state.composing) applySyncedState(cfg, firstShow);
    if (cfg.focus || (firstShow && document.activeElement !== el)) {
      focusHidden(true);
    }
    reportViewport();
  }
  function install(callback) {
    state.emit = callback;
    if (state.installed) return;
    state.installed = true;
    ensureElement();
    window.addEventListener("pointerdown", onGesture, false);
    window.addEventListener("touchend", onGesture, false);
    if (window.visualViewport) {
      window.visualViewport.addEventListener("resize", reportViewport);
      window.visualViewport.addEventListener("scroll", reportViewport);
    }
    window.addEventListener("resize", reportViewport);
    reportViewport();
  }
  window.__ferrousTextInput = {
    install: install,
    sync: sync,
    snapshot: snapshot,
    focus: function () { focusHidden(true); },
    emitSubmit: function () { emit("submit", null); },
    emitCancel: function () { emit("cancel", null); },
    element: function () { return state.el; },
  };
})();
