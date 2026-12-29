(function () {
  if (window.__ferrousTextInput) return;
  var state = {
    installed: false,
    emit: null,
    el: null,
    config: null,
    composing: false,
    suppress: false,
    scrollX: 0,
    scrollY: 0,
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
    el.style.position = "fixed";
    el.style.left = "0";
    el.style.top = "0";
    el.style.width = "2px";
    el.style.height = "20px";
    el.style.padding = "0";
    el.style.margin = "0";
    el.style.border = "0";
    el.style.outline = "none";
    el.style.background = "transparent";
    el.style.color = "transparent";
    el.style.caretColor = "transparent";
    el.style.opacity = "0";
    el.style.fontSize = "16px";
    el.style.lineHeight = "16px";
    el.style.resize = "none";
    el.style.overflow = "hidden";
    el.style.pointerEvents = "none";
    el.style.zIndex = "2147483647";
    el.style.display = "none";
    el.style.transform = "translateZ(0)";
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

  function snapshot(composing) {
    var el = state.el;
    if (!el) return;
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

  function stripNewlines(value) {
    return String(value).replace(/[\r\n]+/g, "");
  }

  function submitAndStrip() {
    var el = state.el;
    if (!el) return;
    var cleaned = stripNewlines(el.value);
    if (cleaned !== el.value) {
      state.suppress = true;
      el.value = cleaned;
      state.suppress = false;
    }
    emit("submit", null);
    snapshot(false);
  }

  function bindElement(el) {
    el.addEventListener("compositionstart", function () {
      state.composing = true;
      snapshot(true);
    });
    el.addEventListener("compositionupdate", function () {
      state.composing = true;
      snapshot(true);
    });
    el.addEventListener("compositionend", function () {
      state.composing = false;
      snapshot(false);
    });
    el.addEventListener("input", function (event) {
      if (state.suppress) return;
      var composing = event && event.isComposing ? true : state.composing;
      var cfg = state.config;
      if (!composing && cfg) {
        var hasBreak = /[\r\n]/.test(el.value);
        var newlineAllowed = cfg.multiline && cfg.enter === "enter";
        if (hasBreak && !newlineAllowed) {
          submitAndStrip();
          return;
        }
      }
      snapshot(composing);
    });
    el.addEventListener("beforeinput", function (event) {
      if (!state.config || state.composing) return;
      var type = event.inputType || "";
      if (type === "insertLineBreak" || type === "insertParagraph") {
        if (shouldSubmitEnter()) {
          event.preventDefault();
          emit("submit", null);
        } else if (!state.config.multiline) {
          event.preventDefault();
        }
      }
    });
    el.addEventListener("keydown", function (event) {
      if (!state.config) return;
      if (event.isComposing || event.keyCode === 229) return;
      if (event.key === "Escape") {
        emit("cancel", null);
        return;
      }
      if (event.key !== "Enter") return;
      var cfg = state.config;
      if (shouldSubmitEnter()) {
        if (event.shiftKey && cfg.multiline) return;
        event.preventDefault();
        emit("submit", null);
      } else if (!cfg.multiline) {
        event.preventDefault();
      }
    });
    el.addEventListener("blur", function () {
      state.composing = false;
    });
  }

  function onGesture() {
    if (state.config && state.config.active) focusHidden(true);
  }

  function reportViewport() {
    var vv = window.visualViewport;
    var height = vv && vv.height ? vv.height : window.innerHeight;
    var top = vv && typeof vv.offsetTop === "number" ? vv.offsetTop : 0;
    emit("viewport", { height: height, offsetTop: top });
  }

  function sync(session) {
    var el = ensureElement();
    if (!session || !session.active) {
      state.config = null;
      state.composing = false;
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
    if (firstShow) state.composing = false;
    if (!state.composing) {
      if (el.value !== cfg.value) {
        state.suppress = true;
        el.value = cfg.value;
        state.suppress = false;
      }
      var current = selection(el);
      if (current.start !== cfg.start || current.end !== cfg.end) {
        try {
          el.setSelectionRange(cfg.start, cfg.end);
        } catch (_) {}
      }
    }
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
    window.addEventListener("click", onGesture, false);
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
