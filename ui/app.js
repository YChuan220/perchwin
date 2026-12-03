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

  // Typing your own answer to a question ("Other…"). The panel never takes the keyboard by itself: only when you click
  // Other or the box, and it hands it back when you send, press Esc or click away. What you typed survives new snapshots.
  var MAX_TYPED = 2000; // hub::MAX_TYPED
  var typing = null; // { askId, text } while the box is open
  var kbd = false; // the panel has the keyboard
  var rebuilding = false; // render() is replacing the box: its blur is not you clicking away

  function takeKeyboard(then) {
    kbd = true;
    call('take_keyboard').then(function (got) {
      if (got === false) toast('Click the box to type');
      if (then) then();
    }, function () { if (then) then(); });
  }

  function giveBackKeyboard() {
    if (!kbd) return;
    kbd = false;
    call('give_back_keyboard');
  }

  function replyBox() {
    return card.querySelector('input.reply');
  }

  function startTyping(ask) {
    typing = { askId: ask.id, text: '' };
    takeKeyboard(function () {
      render();
      var box = replyBox();
      if (box) box.focus();
    });
  }

  function stopTyping() {
    typing = null;
    giveBackKeyboard();
    render();
  }

  function sendTyped(ask, b) {
    var text = (typing && typing.text || '').trim();
    if (!text) { toast('Type an answer first'); return; }
    if (busy[ask.id]) return;
    busy[ask.id] = true;
    if (b) b.disabled = true;
    call('answer_text', { askId: ask.id, text: text })
      .then(function () { typing = null; kbd = false; }) // Rust gave the keyboard back with the answer
      .catch(function (e) { toast(String(e)); if (b) b.disabled = false; })
      .finally(function () { delete busy[ask.id]; });
  }

  function answerBox(ask) {
    var acts = el('div', 'acts answer');
    var box = el('input', 'reply');
    box.type = 'text';
    box.maxLength = MAX_TYPED;
    box.placeholder = 'Your answer';
    box.value = typing.text;
    box.setAttribute('aria-label', 'Your answer');
    var send = button('Send', 'primary', null, function (b) { sendTyped(ask, b); });
    box.addEventListener('input', function () { typing.text = box.value; });
    // Clicking back into the box after clicking away takes the keyboard again.
    box.addEventListener('mousedown', function () { if (!kbd) takeKeyboard(); });
    box.addEventListener('blur', function () { if (!rebuilding) giveBackKeyboard(); });
    box.addEventListener('keydown', function (ev) {
      // Enter while an input method (Chinese, Japanese…) is composing picks a candidate: not a send.
      if (ev.isComposing || ev.keyCode === 229) return;
      if (ev.key === 'Enter') { ev.preventDefault(); sendTyped(ask, send); }
      else if (ev.key === 'Escape') { ev.preventDefault(); stopTyping(); }
    });
    acts.appendChild(box);
    acts.appendChild(send);
    return acts;
  }

  // `more`: on the front card of a stack, how many more wait under it.
  function row(item, mode, more) {
    var inList = mode === 'list';
    var welcome = mode === 'welcome';
    var r = el('section', 'item' + (inList && item.canOpen ? ' link' : '') + (welcome && !item.fresh ? ' old' : ''));
    var top = el('div', 'top');
    top.appendChild(el('span', 'ring ' + item.status));
    top.appendChild(el('span', 'title', item.title));
    if (!welcome) top.appendChild(el('span', 'age', ago(item.at)));
    if (more) {
      var m = el('span', 'count', '+' + more);
      m.title = more + (more === 1 ? ' more waits' : ' more wait') + ' under this one';
      top.appendChild(m);
    }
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
      if (ask && ask.answerable && ask.kind === 'question' && typing && typing.askId === ask.id) {
        acts = answerBox(ask);
      } else if (ask && ask.answerable && ask.kind === 'question') {
        acts.className = 'acts choices';
        ask.options.forEach(function (o, i) {
          acts.appendChild(button(o, i === 0 ? 'primary' : '', null, function (b) { answer(ask, o, b); }));
        });
        var other = button('Other…', 'other', null, function () { startTyping(ask); });
        other.title = 'Type your own answer';
        acts.appendChild(other);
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
  // The browser preview pretends to be on a 1080p screen at 125% (820 px free), whatever window it is drawn in.
  var previewScreen = TAURI ? 0 : 820;
  var shown = false;
  var leaveTimer = 0;

  // Several requests at once: a pile, like cards in a wallet, newest on top. Only one card at a time can be answered.
  // Closed, the top card is whole and the others peek out under it. The mouse on the pile opens it: the top card stays
  // whole and is the one to answer, and under it the rest fan out, each showing its title and what it wants. The card
  // under the mouse rises a little; a click picks it: it opens whole and becomes the one to answer, the cards newer than
  // it (the top card too) stack above it, and the older ones go on below it after a gap. The pile scrolls, and what does
  // not fit runs on past the bottom under a fade, so you can tell there is more.
  var frontId = null; // the card on top: the newest arrival, or the card you are typing in
  var chosenId = null; // the card you clicked in the opened pile: it opens whole
  var fanned = false; // the pile is open
  var fanTimer = 0;
  var pileScroll = 0; // how far the open pile is scrolled, kept when it is drawn again
  var halfView = 400; // the most the open pile may take: half the screen, less the panel's margins

  function reportSize() {
    requestAnimationFrame(function () {
      // offsetWidth/Height ignore the animation's transform: the size the stage will have once the card is out.
      call('resize', { width: stage.offsetWidth, height: stage.offsetHeight });
    });
  }

  function stackEl() {
    return card.querySelector('.stack');
  }

  function setFan(on) {
    var s = stackEl();
    if (!s || fanned === on) return;
    fanned = on;
    if (!on) {
      chosenId = null;
      pileScroll = 0;
    }
    layoutOpen(s);
    s.classList.toggle('fan', on);
    s.scrollTop = pileScroll;
    updateFade();
    reportSize();
  }

  // A click on a card in the open pile: it opens whole. On the top card's strip, back to the top card.
  function choose(sessionId) {
    var s = stackEl();
    if (!s || !fanned) return;
    var next = sessionId === frontId ? null : sessionId;
    if (next === chosenId) return;
    chosenId = next;
    var y = layoutOpen(s);
    // Scrolled so the chosen card shows whole, with a hint of what lies below it.
    var view = s.clientHeight, want = Math.max(0, Math.min(y.top, y.bottom + y.after - view));
    if (want < s.scrollTop || y.bottom > s.scrollTop + view) s.scrollTo({ top: want, behavior: 'smooth' });
    updateFade();
    reportSize();
  }

  function updateFade() {
    var s = stackEl();
    if (!s) return;
    var below = s.scrollHeight - s.scrollTop - s.clientHeight > 2;
    s.parentNode.classList.toggle('more', fanned && below);
  }

  // How far each card behind sticks out below the front one, nearest first: each strip narrower than the last, like a
  // pile of cards seen from above. Deeper than four, a card hides behind the fourth.
  var PILE = [0, 12, 21, 28, 33];
  // Open: OPEN_GAP between the card to answer and the cards below it; each card in the pile shows OPEN_STRIP px (its
  // title and what it wants) above the next; the view ends OPEN_TAIL px into the last card it reaches, so the pile runs
  // on past the bottom.
  var OPEN_GAP = 12, OPEN_STRIP = 56, OPEN_TAIL = 28;
  var seenAsks = {}; // the requests already in the pile: anything else just arrived and lands on top

  // Where each card of the stack is now, so the next drawing can move them from there.
  function stackRects() {
    var out = { rects: {}, front: null };
    [].forEach.call(card.querySelectorAll('.stack > .item'), function (e) {
      out.rects[e.dataset.sid] = e.getBoundingClientRect();
      if (e.classList.contains('front')) out.front = e.dataset.sid;
    });
    return out;
  }

  function renderStack(asks, before) {
    // Newest on top: a pile in the order things happened.
    asks = asks.slice().sort(function (a, b) { return b.at - a.at; });
    var arrived = asks.filter(function (i) { return !seenAsks[i.ask.id]; });
    asks.forEach(function (i) { seenAsks[i.ask.id] = true; });
    if (arrived.length) frontId = arrived[0].sessionId;
    var pick = function (f) { return asks.filter(f)[0]; };
    // The card you are typing in stays on top, even when a newer request lands; otherwise the newest arrival.
    var front = (typing && pick(function (i) { return i.ask.id === typing.askId; }))
      || pick(function (i) { return i.sessionId === frontId; }) || asks[0];
    frontId = front.sessionId;
    if (chosenId === frontId || !pick(function (i) { return i.sessionId === chosenId; })) chosenId = null;
    var ordered = [front].concat(asks.filter(function (i) { return i !== front; }));
    card.classList.add('stacked');
    var wrap = el('div', 'stack-wrap');
    // Drawn in place at once: transitions are for the mouse, not for a card being drawn again.
    var stack = el('div', 'stack instant' + (fanned ? ' fan' : ''));
    stack.style.setProperty('--n', ordered.length);
    stack.style.setProperty('--pile', PILE[Math.min(ordered.length - 1, PILE.length - 1)] + 'px');
    ordered.forEach(function (item, k) {
      var r = row(item, 'alert', k === 0 ? ordered.length - 1 : 0);
      r.classList.add(k === 0 ? 'front' : 'back');
      r.dataset.sid = item.sessionId;
      r.style.setProperty('--k', k);
      var depth = Math.min(k, PILE.length - 1);
      r.style.setProperty('--depth', depth);
      r.style.setProperty('--peek', PILE[depth] + 'px');
      if (k >= PILE.length) r.classList.add('buried');
      // In the open pile a click picks the card (the top card's strip goes back to the top card). Its buttons stop
      // the click themselves, so pressing one answers and picks nothing.
      r.addEventListener('click', function () { choose(item.sessionId); });
      if (k > 0) {
        // The pile opens when the mouse reaches it, not while you are on the card on top.
        r.addEventListener('mouseenter', function () { clearTimeout(fanTimer); setFan(true); });
      }
      stack.appendChild(r);
    });
    // Marks how far the open pile reaches, so it scrolls that far.
    stack.appendChild(el('div', 'pile-end'));
    wrap.appendChild(stack);
    wrap.addEventListener('mouseenter', function () { clearTimeout(fanTimer); });
    wrap.addEventListener('mouseleave', function () { clearTimeout(fanTimer); fanTimer = setTimeout(function () { setFan(false); }, 200); });
    stack.addEventListener('scroll', function () { if (fanned) pileScroll = stack.scrollTop; updateFade(); });
    card.appendChild(wrap);
    // The cards behind are as tall as the front one, so each sticks out by its own strip.
    stack.style.setProperty('--front-h', stack.firstChild.scrollHeight + 'px');
    layoutOpen(stack);
    if (fanned) stack.scrollTop = pileScroll;
    void stack.offsetHeight;
    stack.classList.remove('instant');
    updateFade();
    settle(stack, before);
  }

  // Where each card goes in the open pile. Every card is the size of the tallest, so all are the same size. Returns the
  // chosen card's top and bottom and how much of the pile shows below it.
  function layoutOpen(stack) {
    var items = [].slice.call(stack.querySelectorAll(':scope > .item'));
    if (!items.length) return { top: 0, bottom: 0, after: 0 };
    var H = 0;
    items.forEach(function (r) { H = Math.max(H, r.scrollHeight); });
    var S = OPEN_STRIP, G = OPEN_GAP;
    var c = Math.max(0, items.findIndex(function (r) { return r.dataset.sid === chosenId; }));
    items.forEach(function (r, i) {
      // Above the chosen card each shows a strip; the chosen one whole; after a gap, the older ones as strips again.
      var y = i <= c ? i * S : c * S + H + G + (i - c - 1) * S;
      if (c === 0 && i > 0) y = H + G + (i - 1) * S;
      r.style.setProperty('--open-y', y + 'px');
      r.classList.toggle('chosen', i === c);
    });
    var below = items.length - 1 - c, top = c * S, bottom = top + H;
    var reach = below ? bottom + G + (below - 1) * S + H : bottom;
    // The view ends a little way into the last card it reaches, or at half the screen, whichever comes first.
    var hint = below ? bottom + G + below * S + OPEN_TAIL : bottom;
    var view = Math.min(reach, hint, Math.max(halfView, bottom));
    stack.style.setProperty('--card-h', H + 'px');
    stack.style.setProperty('--open-view', view + 'px');
    var end = stack.querySelector(':scope > .pile-end');
    if (end) end.style.top = reach + 'px';
    return { top: top, bottom: bottom, after: below ? G + OPEN_TAIL : 0 };
  }

  // Moves the cards from where they were to where they are now: the ones a new card lands on sink into the pile, and
  // one brought forward rises out of it. A card that was not there before drops onto the top from just above, inside
  // the panel, so none of it (its buttons least of all) is ever cut off by the panel's edge on the way.
  function settle(stack, before) {
    if (!before || !stack.animate || matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    var had = Object.keys(before.rects).length;
    [].forEach.call(stack.children, function (r) {
      var was = before.rects[r.dataset.sid];
      // The card that was on top keeps its height and what it says while it sinks, so nothing on it is cut off; it
      // shrinks to the pile's size as its text fades.
      if (was && r.dataset.sid === before.front && r.classList.contains('back') && !stack.classList.contains('fan')) {
        [].forEach.call(r.children, function (c) { c.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 200, easing: 'ease-in' }); });
        r.animate([{ height: was.height + 'px' }, { height: getComputedStyle(r).height }], { duration: 320, easing: 'cubic-bezier(0.2, 0.9, 0.3, 1)' });
      }
      var opts = { duration: 320, easing: 'cubic-bezier(0.2, 0.9, 0.3, 1)', composite: 'add' };
      if (was) {
        var now = r.getBoundingClientRect();
        var dx = was.left - now.left, dy = was.top - now.top;
        if (Math.abs(dx) > 0.5 || Math.abs(dy) > 0.5) r.animate([{ transform: 'translate(' + dx + 'px,' + dy + 'px)' }, { transform: 'translate(0, 0)' }], opts);
      } else if (had && r.classList.contains('front')) {
        // A card is not see-through: it covers the old one at once, and only its own text fades in, so the two never
        // show through each other. The move adds onto where the card sits.
        r.animate([{ transform: 'translateY(-10px) scale(1.03)' }, { transform: 'translate(0, 0)' }],
          { duration: 320, easing: 'cubic-bezier(0.2, 0.9, 0.3, 1)', composite: 'add' });
        [].forEach.call(r.children, function (c) { c.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 220, delay: 60, easing: 'ease-out', fill: 'backwards' }); });
      }
    });
  }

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

  // Whether this snapshot still has the question you are typing an answer to.
  function stillAsked(askId) {
    return snap.mode !== 'hidden' && snap.items.some(function (i) {
      return i.ask && i.ask.id === askId && i.ask.answerable && i.ask.kind === 'question';
    });
  }

  function render() {
    if (typing && !stillAsked(typing.askId)) {
      // Answered in the app, or gone: the box goes, and so does the keyboard.
      typing = null;
      giveBackKeyboard();
    }
    if (snap.mode === 'hidden') {
      // Next time, a stack starts stacked, its newest request on top.
      frontId = null;
      chosenId = null;
      pileScroll = 0;
      seenAsks = {};
      fanned = false;
      leave();
      return;
    }
    clearTimeout(leaveTimer);
    // Rebuilding replaces the box: keep the caret where it was if you were typing.
    var old = replyBox();
    var caret = old && document.activeElement === old ? [old.selectionStart, old.selectionEnd] : null;
    rebuilding = true;
    var before = stackRects();
    card.textContent = '';
    card.classList.remove('stacked');
    card.hidden = false;
    // No taller than the screen's free space, less the gap and the shadow's room: past that, the card scrolls.
    var avail = previewScreen || screen.availHeight;
    if (avail) document.documentElement.style.setProperty('--card-max', Math.min(600, avail - 48) + 'px');
    // An open pile takes at most half the screen, panel and all.
    halfView = Math.max(200, Math.round((avail || 800) / 2) - 36);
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
    var asks = snap.mode === 'alert' ? snap.items.filter(function (i) { return i.ask && i.status === 'asking'; }) : [];
    if (asks.length >= 2) {
      renderStack(asks, before);
      // What just finished is not waiting on you: it stays out of the stack, below it.
      snap.items.forEach(function (item) { if (asks.indexOf(item) < 0) card.appendChild(row(item, snap.mode)); });
    } else {
      frontId = null;
      chosenId = null;
      fanned = false;
      snap.items.forEach(function (item) { card.appendChild(row(item, snap.mode)); });
    }
    var box = replyBox();
    if (box && caret) {
      box.focus();
      box.setSelectionRange(caret[0], caret[1]);
    }
    rebuilding = false;
    reportSize();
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
    samples.stack = { mode: 'alert', items: samples.ask.items.concat(samples.question.items, [
      { sessionId: 'f', title: 'Notes app', folder: 'notes', status: 'asking', text: 'Claude wants to edit export.ts', at: now - 90000, inApp: true, canOpen: true,
        ask: { id: 'r3', kind: 'permission', title: 'Claude wants to edit export.ts', subject: 'src/export.ts', answerable: true, options: [] } },
      { sessionId: 'g', title: 'Blog', folder: 'blog', status: 'asking', text: 'Claude wants to open docs.rs', at: now - 150000, inApp: true, canOpen: true,
        ask: { id: 'r4', kind: 'permission', title: 'Claude wants to open docs.rs', subject: 'https://docs.rs/tauri', answerable: true, options: [] } },
      { sessionId: 'h', title: 'Spacebar', folder: 'spacebar', status: 'asking', text: 'Claude wants to run a command', at: now - 240000, inApp: true, canOpen: true,
        ask: { id: 'r5', kind: 'permission', title: 'Claude wants to run a command', subject: 'pnpm wxt build', answerable: true, options: [] } },
      { sessionId: 'i', title: 'Prep!', folder: 'prep', status: 'asking', text: 'Claude wants to edit page.tsx', at: now - 400000, inApp: true, canOpen: true,
        ask: { id: 'r6', kind: 'permission', title: 'Claude wants to edit page.tsx', subject: 'app/page.tsx', answerable: true, options: [] } }
    ]) };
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
    // For screenshots without a mouse: &fan=1 opens the pile; &pick=N also picks its Nth card under the top one.
    snap = sample;
    render();
    var pickAt = (location.search.match(/[?&]pick=([0-9]+)/) || [])[1];
    if (/[?&]fan=1/.test(location.search) || pickAt != null) {
      // Straight to the end state, without the transitions, so a screenshot shows where everything ends up.
      var opened = stackEl();
      opened.classList.add('instant');
      setFan(true);
      var picked = pickAt != null && opened.querySelectorAll(':scope > .back')[+pickAt];
      if (picked) choose(picked.dataset.sid);
      void opened.offsetHeight;
      opened.classList.remove('instant');
    }
    // Press N for a new request landing on top (for watching the pile, or recording it).
    var landed = 0;
    document.addEventListener('keydown', function (ev) {
      if (ev.key !== 'n' || snap.mode === 'hidden') return;
      landed++;
      snap = { mode: snap.mode, heading: snap.heading, items: snap.items.concat([{ sessionId: 'n' + landed, title: 'New session ' + landed,
        folder: 'demo', status: 'asking', text: 'Claude wants to run a command', at: Date.now(), inApp: true, canOpen: true,
        ask: { id: 'rn' + landed, kind: 'permission', title: 'Claude wants to run a command', subject: 'cargo test', answerable: true, options: [] } }]) };
      render();
    });
    document.addEventListener('click', function (ev) {
      // A click that re-drew the card (bringing one to the front) leaves its target detached: not a click outside.
      if (!ev.target.isConnected || card.contains(ev.target)) return;
      snap = snap.mode === 'hidden' ? sample : { mode: 'hidden', items: [] };
      render();
    });
  }
})();
