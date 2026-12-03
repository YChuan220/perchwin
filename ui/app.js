/* PerchWin's card. Rust decides everything and sends a snapshot; this page draws it and reports what you chose.
   Outside the app (opened in a browser) it draws sample data, so the design can be worked on without Windows. */

(function () {
  'use strict';

  var TAURI = window.__TAURI__;
  var card = document.getElementById('card');
  var toastEl = document.getElementById('toast');
  var snap = { mode: 'hidden', items: [] };
  var busy = {};

  function call(cmd, args) {
    if (!TAURI) { console.log('[perchwin]', cmd, args || {}); return Promise.resolve(); }
    return TAURI.core.invoke(cmd, args || {});
  }

  function el(tag, cls, text) {
    var e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    return e;
  }

  function button(label, cls, key, onClick) {
    var b = el('button', 'b' + (cls ? ' ' + cls : ''), label);
    if (key) b.appendChild(el('kbd', null, key));
    b.addEventListener('click', function (ev) { ev.stopPropagation(); onClick(b); });
    return b;
  }

  function ago(at) {
    var s = Math.max(0, Math.round((Date.now() - at) / 1000));
    if (s < 45) return 'now';
    var m = Math.round(s / 60);
    if (m < 60) return m + 'm';
    var h = Math.round(m / 60);
    return h < 24 ? h + 'h' : Math.round(h / 24) + 'd';
  }

  function toast(text) {
    toastEl.textContent = text;
    toastEl.hidden = false;
    clearTimeout(toast.t);
    toast.t = setTimeout(function () { toastEl.hidden = true; }, 2600);
  }

  function answer(ask, choice, b) {
    if (busy[ask.id]) return;
    busy[ask.id] = true;
    if (b) b.disabled = true;
    call('answer', { askId: ask.id, choice: choice })
      .catch(function (e) { toast(String(e)); })
      .finally(function () { delete busy[ask.id]; });
  }

  function open(item) {
    call('open_session', { sessionId: item.sessionId }).catch(function (e) { toast(String(e)); });
  }

  function row(item, mode) {
    var inList = mode === 'list';
    var welcome = mode === 'welcome';
    var r = el('section', 'item' + (inList && item.canOpen ? ' link' : '') + (welcome && !item.fresh ? ' old' : ''));
    var top = el('div', 'top');
    top.appendChild(el('span', 'ring ' + item.status));
    top.appendChild(el('span', 'title', item.title));
    if (!welcome) top.appendChild(el('span', 'age', ago(item.at)));
    if (!inList && !welcome && item.status !== 'asking') {
      var x = el('button', 'x', '×');
      x.title = 'Dismiss';
      x.addEventListener('click', function (ev) { ev.stopPropagation(); call('dismiss', { sessionId: item.sessionId }); });
      top.appendChild(x);
    }
    r.appendChild(top);
    if (welcome && item.line) r.appendChild(el('div', 'text ' + (item.fresh || item.status === 'asking' ? item.status : ''), item.line));
    else r.appendChild(el('div', 'text ' + item.status, item.text));

    var ask = item.ask;
    if (ask && ask.subject) {
      r.appendChild(el('div', 'subject' + (ask.kind === 'permission' ? '' : ' plain'), ask.subject));
    }
    if (!ask && item.outcome) r.appendChild(el('div', 'outcome', item.outcome));

    if (!inList) {
      var acts = el('div', 'acts');
      if (ask && ask.answerable && ask.kind === 'question') {
        acts.className = 'acts choices';
        ask.options.forEach(function (o, i) {
          acts.appendChild(button(o, i === 0 ? 'primary' : '', null, function (b) { answer(ask, o, b); }));
        });
      } else if (ask && ask.answerable) {
        if (ask.always && ask.always.rules.length) {
          // The rule Claude Code offered, shown before you take it: what it lets through, and where it is kept.
          var rule = el('div', 'rule');
          rule.appendChild(el('span', null, 'Always allow keeps '));
          ask.always.rules.forEach(function (text, i) {
            if (i) rule.appendChild(document.createTextNode(', '));
            rule.appendChild(el('code', null, text));
          });
          rule.appendChild(el('span', null, ' ' + ask.always.scope + '.'));
          r.appendChild(rule);
          var always = button('Always allow', 'quiet', null, function (b) { answer(ask, 'always', b); });
          always.title = 'Allow, and don’t ask again: ' + ask.always.rules.join(', ');
          acts.appendChild(always);
        }
        acts.appendChild(button('Deny', '', null, function (b) { answer(ask, 'deny', b); }));
        acts.appendChild(button('Allow', 'primary', null, function (b) { answer(ask, 'allow', b); }));
      } else if (item.canOpen) {
        var label = ask ? (item.inApp ? 'Answer in Claude' : 'Answer in VS Code') : (welcome ? 'Pick up' : 'Jump back');
        acts.appendChild(button(label, ask || (welcome && item.fresh) ? 'primary' : '', null, function () { open(item); }));
      }
      if (acts.childNodes.length) r.appendChild(acts);
    } else if (item.canOpen) {
      r.addEventListener('click', function () { open(item); });
    }
    return r;
  }

  var stage = document.getElementById('stage');
  var shown = false;
  var leaveTimer = 0;

  // Plays one of the corner animations from its start.
  function play(cls) {
    card.classList.remove('entering', 'leaving');
    void card.offsetWidth;
    card.classList.add(cls);
  }

  // Tucks the card back into the corner, then lets Rust take the panel away.
  function leave() {
    // Already tucking in (busy sessions send idle snapshots all the time): its end hides the panel.
    if (!shown && card.classList.contains('leaving')) return;
    if (!shown) { call('hide'); return; }
    shown = false;
    play('leaving');
    var done = function () {
      clearTimeout(leaveTimer);
      card.removeEventListener('animationend', done);
      if (shown) return;
      card.hidden = true;
      card.textContent = '';
      card.classList.remove('leaving');
      call('hide');
    };
    card.addEventListener('animationend', done);
    leaveTimer = setTimeout(done, 400); // in case the animation never ends (say, the panel is already gone)
  }

  function render() {
    if (snap.mode === 'hidden') { leave(); return; }
    clearTimeout(leaveTimer);
    card.textContent = '';
    card.hidden = false;
    // No taller than the screen's free space, less the gap and the shadow's room: past that, the card scrolls.
    if (screen.availHeight) document.documentElement.style.setProperty('--card-max', Math.min(600, screen.availHeight - 48) + 'px');
    if (!shown || card.classList.contains('leaving')) play('entering');
    shown = true;
    if (snap.mode === 'list' || snap.mode === 'welcome') {
      var head = el('div', 'head');
      var h = el('div', 'heading');
      h.appendChild(el('h1', null, snap.heading || 'Sessions'));
      if (snap.note) h.appendChild(el('span', 'note', snap.note));
      head.appendChild(h);
      if (snap.mode === 'welcome') {
        head.appendChild(button('Not now', '', null, function () { call('close_list'); }));
      } else {
        var x = el('button', 'x', '×');
        x.title = 'Close (Ctrl+Alt+P)';
        x.addEventListener('click', function () { call('close_list'); });
        head.appendChild(x);
      }
      card.appendChild(head);
      if (!snap.items.length) {
        card.appendChild(el('div', 'empty', snap.mode === 'welcome'
          ? 'Nothing happened in your sessions in the last day.'
          : 'Nothing yet. Sessions show up here once Claude Code runs with live status on.'));
      }
    }
    snap.items.forEach(function (item) { card.appendChild(row(item, snap.mode)); });
    requestAnimationFrame(function () {
      // offsetWidth/Height ignore the animation's transform: the size the stage will have once the card is out.
      call('resize', { width: stage.offsetWidth, height: stage.offsetHeight });
    });
  }

  if (TAURI) {
    TAURI.event.listen('edge', function (e) { document.body.classList.toggle('from-bottom', e.payload === 'bottom'); });
    TAURI.event.listen('snapshot', function (e) { snap = e.payload; render(); });
    call('ready');
    setInterval(function () { if (snap.mode !== 'hidden') render(); }, 30000);
  } else {
    // A browser preview with sample data: ?s=ask, ?s=question, ?s=done, ?s=list
    var now = Date.now();
    var samples = {
      ask: { mode: 'alert', items: [{ sessionId: 'a', title: 'Fix the hero', folder: 'site', status: 'asking', text: 'Claude wants to run a command', at: now - 20000, inApp: true, canOpen: true,
        ask: { id: 'r1', kind: 'permission', title: 'Claude wants to run a command', subject: 'npm run build && npm test', answerable: true, options: [],
          always: { rules: ['Bash(npm run build *)', 'Bash(npm test *)'], scope: 'in this project, just for you' } } }] },
      question: { mode: 'alert', items: [{ sessionId: 'b', title: 'Pick a database', folder: 'api', status: 'asking', text: 'Claude asked you something', at: now - 60000, inApp: true, canOpen: true,
        ask: { id: 'r2', kind: 'question', title: 'Claude asked you something', subject: 'Which database should the API use?', answerable: true, options: ['Postgres', 'SQLite'] } }] },
      done: { mode: 'alert', items: [{ sessionId: 'c', title: 'portfolio', folder: 'portfolio', status: 'finished', text: 'Claude finished', outcome: 'The page transitions now run at 60 fps on the home page.', at: now - 5000, inApp: false, canOpen: true }] },
    };
    samples.welcome = { mode: 'welcome', heading: 'While you were away', note: 'Away for 42m', items: [
      Object.assign({}, samples.question.items[0], { line: 'Waiting on you for 18m', fresh: true }),
      Object.assign({}, samples.done.items[0], { line: 'Finished 9m after you left', fresh: true }),
      { sessionId: 'e', title: 'Notes app', status: 'finished', text: 'Claude finished', outcome: 'Added the export button.', line: '2h ago', fresh: false, at: now - 7200000, inApp: true, canOpen: true }] };
    samples.list = { mode: 'list', heading: 'Sessions', items: samples.ask.items.concat(samples.done.items, [{ sessionId: 'd', title: 'Notes app', status: 'working', text: 'Claude Code is working', at: now - 400000, inApp: true, canOpen: true }]) };
    var pick = (location.search.match(/s=(\w+)/) || [])[1] || 'ask';
    var bottom = /edge=bottom/.test(location.search);
    // A pretend desktop: a taskbar along the top (or ?edge=bottom) and the panel in its corner. Click to replay.
    document.body.classList.toggle('from-bottom', bottom);
    document.body.style.cssText = 'background:#3b4a6b;height:100vh;';
    var bar = el('div');
    bar.style.cssText = 'position:fixed;left:0;right:0;height:48px;background:#1c1c1f;z-index:1;' + (bottom ? 'bottom:0' : 'top:0');
    document.body.appendChild(bar);
    stage.style.cssText = 'position:fixed;right:0;outline:1px dashed rgba(255,255,255,0.25);' + (bottom ? 'bottom:48px' : 'top:48px');
    var sample = samples[pick] || samples.ask;
    snap = sample;
    render();
    document.addEventListener('click', function (ev) {
      if (card.contains(ev.target)) return;
      snap = snap.mode === 'hidden' ? sample : { mode: 'hidden', items: [] };
      render();
    });
  }
})();
