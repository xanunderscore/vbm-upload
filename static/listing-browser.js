(() => {
  const links = [...document.querySelectorAll("ul a")];
  if (!links.length) return; // not a listing page, leave it alone

  /* ---------- storage (safe if blocked) ---------- */
  const store = {
    get(k, d) {
      try {
        return JSON.parse(localStorage.getItem("nb." + k)) ?? d;
      } catch {
        return d;
      }
    },
    set(k, v) {
      try {
        localStorage.setItem("nb." + k, JSON.stringify(v));
      } catch {}
    },
  };
  /* ---------- on/off switch ---------- */
  // Turned off (remembered per browser) or ?plain in the URL (one-off): leave the
  // original listing alone and only add a small button to turn the browser back on.
  const plainParam = new URLSearchParams(location.search).has("plain");
  if (store.get("off", false) || plainParam) {
    const b = document.createElement("button");
    b.textContent = "✨ Fancy view";
    b.title = "Switch back to the searchable listing browser";
    b.style.cssText =
      "position:fixed;right:16px;bottom:16px;z-index:9999;padding:8px 14px;border-radius:99px;" +
      "border:1px solid #6cb6ff;background:#171c23;color:#6cb6ff;font:600 13px system-ui,sans-serif;cursor:pointer;" +
      "box-shadow:0 4px 14px #0006";
    b.addEventListener("click", () => {
      store.set("off", false);
      plainParam
        ? (location.href = location.pathname + location.hash)
        : location.reload();
    });
    document.body.append(b);
    return;
  }

  let favs = new Set(store.get("favs", []));
  let recents = store.get("recents", []);
  let view = store.get("view", "grid");
  let sortMode = store.get("sort", "az"); // 'az' | 'exp'

  /* ---------- name handling ---------- */
  const title =
    document.querySelector("h1")?.textContent.trim() || document.title;

  // Special-case name fixes, applied after the general prettifying.
  // Add more [regex, replacement] pairs here when something reads wrong.
  const FIXES = [
    // Omega raids: "Deltascape V40" -> "Deltascape V4.0" (folder names drop the dot)
    [/\b(Alpha|Delta|Sigma|Omega)scape V(\d)(\d)\b/g, "$1scape V$2.$3"],
  ];

  const pretty = (s) => {
    let out = decodeURIComponent(s)
      .replace(/\/$/, "")
      .replace(/([a-z])([A-Z0-9])/g, "$1 $2")
      .replace(/(\d)([A-Z])/g, "$1 $2")
      .replace(/([A-Z]+)([A-Z][a-z])/g, "$1 $2")
      .replace(/-/g, " / ");
    for (const [re, rep] of FIXES) out = out.replace(re, rep);
    return out;
  };

  // Matching keys: lowercase letters/digits only. Two variants because folder names
  // sometimes turn "ü" into "u" and sometimes drop it ("FnfterKreis").
  const keysFor = (s) => {
    const a = s
      .normalize("NFD")
      .replace(/[̀-ͯ]/g, "")
      .toLowerCase()
      .replace(/[^a-z0-9]/g, "");
    const b = s.toLowerCase().replace(/[^a-z0-9]/g, "");
    return a === b ? [a] : [a, b];
  };
  const cap = (s) => s.charAt(0).toUpperCase() + s.slice(1);

  // Difficulty / content badges, checked against the display name
  const BADGES = [
    ["Savage", /\bSavage\b/i, "#ff6b6b"],
    ["Ultimate", /\bUltimate\b|\bUnending\b/i, "#c792ea"],
    ["Extreme", /\bExtreme\b|\bMinstrel\b/i, "#ffa94d"],
    ["Unreal", /\bUnreal\b/i, "#4dd0e1"],
    ["Chaotic", /\bChaotic\b/i, "#f06595"],
    ["Criterion", /\bCriterion\b/i, "#94d82d"],
  ];

  const EXP_SHORT = { 0: "ARR", 1: "HW", 2: "SB", 3: "ShB", 4: "EW", 5: "DT" };
  const shortExp = (id, name) =>
    EXP_SHORT[id] ||
    name
      .split(/\s+/)
      .map((w) => w[0])
      .join("") ||
    "?";

  const items = links
    .map((a) => {
      const name = a.textContent.trim();
      return { href: a.href, name, dir: name.endsWith("/"), duty: null };
    })
    .filter((i) => i.name !== "../" && i.name !== "..");

  function finishItem(i) {
    i.label = i.duty ? cap(i.duty.en) : pretty(i.name);
    i.badges = BADGES.filter(([, re]) => re.test(i.label));
    i.hay = [
      i.name,
      pretty(i.name),
      i.label,
      i.duty?.type || "",
      i.duty?.exName || "",
    ]
      .join(" ")
      .toLowerCase();
  }
  items.forEach(finishItem);

  /* ---------- duty data from XIVAPI (cached 7 days) ---------- */
  const API =
    "https://v2.xivapi.com/api/sheet/ContentFinderCondition?limit=500&fields=" +
    encodeURIComponent(
      "Name,Name@lang(de),Name@lang(fr),ContentType.Name,TerritoryType.ExVersion.Name",
    );

  function getJSON(url) {
    return new Promise((resolve, reject) => {
      if (typeof GM_xmlhttpRequest === "function") {
        GM_xmlhttpRequest({
          method: "GET",
          url,
          timeout: 20000,
          onload: (r) => {
            if (r.status !== 200) return reject(new Error("HTTP " + r.status));
            try {
              resolve(JSON.parse(r.responseText));
            } catch (e) {
              reject(e);
            }
          },
          onerror: reject,
          ontimeout: reject,
        });
      } else {
        fetch(url)
          .then((r) =>
            r.ok ? r.json() : Promise.reject(new Error("HTTP " + r.status)),
          )
          .then(resolve, reject);
      }
    });
  }

  async function loadDuties(force) {
    const cached = store.get("duties", null);
    if (!force && cached && Date.now() - cached.t < 7 * 864e5) return cached.d;
    const d = [];
    let after = -1;
    for (let guard = 0; guard < 40; guard++) {
      const j = await getJSON(API + (after >= 0 ? "&after=" + after : ""));
      if (!j.rows?.length) break;
      for (const r of j.rows) {
        const f = r.fields || {};
        if (!f.Name) continue;
        const ex = f.TerritoryType?.fields?.ExVersion;
        // [en, de, fr, contentType, expansionId, expansionName]
        d.push([
          f.Name,
          f["Name@lang(de)"] || "",
          f["Name@lang(fr)"] || "",
          f.ContentType?.fields?.Name || "",
          ex?.value ?? -1,
          ex?.fields?.Name || "",
        ]);
      }
      after = j.rows[j.rows.length - 1].row_id;
    }
    if (d.length) store.set("duties", { t: Date.now(), d });
    return d;
  }

  function applyDuties(rows) {
    const map = new Map();
    for (const [en, de, fr, type, exId, exName] of rows) {
      const duty = { en, type, exId, exName };
      for (const n of [en, de, fr])
        if (n) for (const k of keysFor(n)) if (!map.has(k)) map.set(k, duty);
    }
    let hit = 0;
    for (const i of items) {
      const k = keysFor(i.name.replace(/\/$/, ""))[0];
      i.duty = map.get(k) || null;
      if (i.duty) hit++;
      finishItem(i);
    }
    return hit;
  }

  /* ---------- styles ---------- */
  document.head.insertAdjacentHTML(
    "beforeend",
    `<style>
    :root{--bg:#0f1216;--panel:#171c23;--panel2:#1d232c;--line:#262d38;--text:#d7dce2;--dim:#7d8794;--accent:#6cb6ff;--star:#ffd43b}
    html{scroll-behavior:smooth;scroll-padding-top:100px}
    body{margin:0;background:var(--bg);color:var(--text);font:14px/1.4 system-ui,'Segoe UI',sans-serif}
    #nb{max-width:1280px;margin:auto;padding:0 20px 60px}
    #nb header{position:sticky;top:0;background:color-mix(in srgb,var(--bg) 88%,transparent);backdrop-filter:blur(8px);padding:12px 0 8px;z-index:5;border-bottom:1px solid var(--line)}
    #nb .bar{display:flex;gap:10px;align-items:center}
    #nb h1{margin:0;font-size:20px;color:var(--accent);white-space:nowrap}
    #nb .crumbs{font-size:12px;color:var(--dim);margin:2px 0 0}
    #nb .crumbs a{color:var(--dim);text-decoration:none}
    #nb .crumbs a:hover{color:var(--accent)}
    #nb .search{flex:1;position:relative}
    #nb input{width:100%;box-sizing:border-box;padding:9px 12px 9px 34px;border-radius:9px;border:1px solid var(--line);background:var(--panel);color:inherit;font-size:15px;outline:none;transition:border-color .15s,box-shadow .15s}
    #nb input:focus{border-color:var(--accent);box-shadow:0 0 0 3px #6cb6ff22}
    #nb .search::before{content:'🔍';position:absolute;left:10px;top:50%;transform:translateY(-50%);font-size:13px;opacity:.6}
    #nb .btn{background:var(--panel);border:1px solid var(--line);color:var(--text);border-radius:8px;padding:7px 10px;cursor:pointer;font-size:13px;white-space:nowrap;text-decoration:none}
    #nb .btn:hover{border-color:var(--accent)}
    #nb .count{color:var(--dim);white-space:nowrap;font-variant-numeric:tabular-nums;min-width:70px;text-align:right}
    #nb .status{font-size:11px;color:var(--dim);margin-left:auto}
    #nb .az{display:flex;flex-wrap:wrap;gap:2px;margin-top:8px;align-items:center}
    #nb .az a{font-size:11px;padding:2px 6px;border-radius:4px;color:var(--dim);text-decoration:none}
    #nb .az a:hover{background:var(--panel2);color:var(--accent)}
    #nb .az a.off{opacity:.2;pointer-events:none}
    #nb h2{font-size:12px;letter-spacing:.12em;color:var(--dim);margin:22px 0 8px;display:flex;align-items:center;gap:8px}
    #nb h2::after{content:'';flex:1;height:1px;background:var(--line)}
    #nb h2 .n{opacity:.6;letter-spacing:0}
    #nb .grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(260px,1fr));gap:6px}
    #nb.list .grid{grid-template-columns:1fr;gap:2px}
    #nb.list .card{padding:5px 60px 5px 10px;display:flex;align-items:center;gap:10px}
    #nb.list .card small{display:inline;margin-left:auto}
    #nb .card{position:relative;display:block;padding:9px 60px 9px 11px;border-radius:8px;background:var(--panel);color:var(--text);text-decoration:none;border:1px solid transparent;transition:background .12s,border-color .12s;animation:nbIn .18s ease-out both}
    #nb .card:hover{background:var(--panel2);border-color:#6cb6ff66}
    #nb .card.sel{border-color:var(--accent);background:var(--panel2);box-shadow:0 0 0 3px #6cb6ff22}
    #nb .card small{display:block;color:var(--dim);opacity:.75;font-size:11px;font-family:ui-monospace,Consolas,monospace;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
    #nb .card small .meta{font-family:system-ui,sans-serif;opacity:.9}
    #nb .card mark{background:#6cb6ff40;color:#fff;border-radius:2px;padding:0 1px}
    #nb .badge{display:inline-block;font-size:10px;font-weight:600;padding:1px 6px;border-radius:99px;margin-left:6px;vertical-align:1px;border:1px solid currentColor}
    #nb .acts{position:absolute;right:6px;top:50%;transform:translateY(-50%);display:flex;gap:2px}
    #nb .act{background:none;border:none;cursor:pointer;font-size:14px;color:var(--dim);opacity:0;transition:opacity .12s,color .12s,transform .12s;padding:2px 3px;line-height:1}
    #nb .card:hover .act,#nb .card.sel .act,#nb .act.on{opacity:1}
    #nb .act.on{color:var(--star)}
    #nb .act:hover{transform:scale(1.25);color:var(--accent)}
    #nb .act.on:hover{color:var(--star)}
    #nb .empty{text-align:center;color:var(--dim);padding:60px 0;font-size:15px}
    #nb .hint{color:var(--dim);font-size:12px;margin-top:30px;text-align:center}
    #nb kbd{background:var(--panel2);border:1px solid var(--line);border-bottom-width:2px;border-radius:4px;padding:0 5px;font-size:11px}
    @keyframes nbIn{from{opacity:0;transform:translateY(3px)}to{opacity:1;transform:none}}
  </style>`,
  );

  /* ---------- skeleton ---------- */
  function esc(s) {
    return String(s).replace(
      /[&<>"]/g,
      (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c],
    );
  }

  const parts = location.pathname.split("/").filter(Boolean); // ['list', 'Foo', ...]
  let crumbPath = "/";
  const crumbs = parts
    .map((p, idx) => {
      crumbPath += p + "/";
      const label = idx === 0 ? "home" : pretty(p);
      return idx === parts.length - 1
        ? `<span>${esc(label)}</span>`
        : `<a href="${crumbPath}">${esc(label)}</a>`;
    })
    .join(" / ");

  document.body.innerHTML = `<div id="nb" class="${view}"><header>
      <div class="bar">
        ${parts.length > 1 ? '<a class="btn" href="../" title="Up one folder (Backspace)">⬆</a>' : ""}
        <div><h1></h1><div class="crumbs">${crumbs}</div></div>
        <div class="search"><input placeholder="Search…  (names, expansion, Raids, Trials…)" spellcheck="false"></div>
        <button class="btn" id="nbSort" title="Sort A–Z / by expansion (S)"></button>
        <button class="btn" id="nbView" title="Toggle grid/list (V)"></button>
        <button class="btn" id="nbOff" title="Go back to the plain listing (remembered in this browser)">📄 Classic</button>
        <span class="count"></span>
      </div>
      <nav class="az"></nav>
    </header><main></main>
    <div class="hint"><kbd>/</kbd> search · <kbd>↑↓←→</kbd> move · <kbd>Enter</kbd> open · <kbd>F</kbd> favorite · <kbd>W</kbd> wiki · <kbd>S</kbd> sort · <kbd>V</kbd> view · <kbd>Esc</kbd> clear · <kbd>Backspace</kbd> up</div>
  </div>`;
  document.querySelector("#nb h1").textContent = title;

  const root = document.getElementById("nb");
  const input = root.querySelector("input");
  const main = root.querySelector("main");
  const count = root.querySelector(".count");
  const az = root.querySelector(".az");
  const viewBtn = root.querySelector("#nbView");
  const sortBtn = root.querySelector("#nbSort");
  let cards = [];
  let sel = -1;
  let status = "";

  // Highlight search terms in a string (escapes first, never touches tags)
  function hl(text, terms) {
    let out = esc(text);
    for (const t of terms) {
      const re = new RegExp(
        "(" + esc(t).replace(/[.*+?^${}()|[\]\\]/g, "\\$&") + ")",
        "ig",
      );
      out = out.replace(
        /(<[^>]*>)|([^<]+)/g,
        (m, tag, txt) => tag || txt.replace(re, "<mark>$1</mark>"),
      );
    }
    return out;
  }

  const wikiUrl = (i) =>
    "https://ffxiv.consolegameswiki.com/mediawiki/index.php?title=Special:Search&go=Go&search=" +
    encodeURIComponent(i.duty ? i.duty.en : i.label);

  function card(i, terms) {
    const a = document.createElement("a");
    a.className = "card";
    a.href = i.href;
    a.dataset.href = i.href;
    const badges = i.badges
      .map(([n, , c]) => `<span class="badge" style="color:${c}">${n}</span>`)
      .join("");
    const meta = i.duty
      ? ` <span class="meta">· ${esc(i.duty.type || "Duty")} · ${esc(shortExp(i.duty.exId, i.duty.exName))}</span>`
      : "";
    a.innerHTML = `<span>${i.dir ? "📁" : "📄"} ${hl(i.label, terms)}${badges}</span>
      <small>${hl(i.name, terms)}${meta}</small>
      <span class="acts">
        <button class="act wiki" title="Open wiki page (W)">📖</button>
        <button class="act star ${favs.has(i.href) ? "on" : ""}" title="Favorite (F)">${favs.has(i.href) ? "★" : "☆"}</button>
      </span>`;
    a.querySelector(".star").addEventListener("click", (e) => {
      e.preventDefault();
      e.stopPropagation();
      toggleFav(i.href);
    });
    a.querySelector(".wiki").addEventListener("click", (e) => {
      e.preventDefault();
      e.stopPropagation();
      window.open(wikiUrl(i), "_blank");
    });
    a.addEventListener("click", () => remember(i));
    return a;
  }

  function section(label, list, terms, id, n) {
    if (!list.length) return;
    const h = document.createElement("h2");
    h.innerHTML = esc(label) + (n ? ` <span class="n">${n}</span>` : "");
    if (id) h.id = id;
    const g = document.createElement("div");
    g.className = "grid";
    list.forEach((i, idx) => {
      const c = card(i, terms);
      c.style.animationDelay = Math.min(idx * 8, 200) + "ms";
      g.append(c);
    });
    main.append(h, g);
  }

  function groupsFor(hits) {
    const groups = new Map();
    const add = (k, label, i) => {
      if (!groups.has(k)) groups.set(k, { label, list: [] });
      groups.get(k).list.push(i);
    };
    if (sortMode === "exp") {
      for (const i of hits) {
        if (i.duty && i.duty.exId >= 0)
          add("x" + i.duty.exId, i.duty.exName.toUpperCase(), i);
        else add("x99", "OTHER / UNMATCHED", i);
      }
      const sorted = [...groups.entries()].sort(
        (a, b) => +a[0].slice(1) - +b[0].slice(1),
      );
      for (const [, g] of sorted) {
        g.list.sort(
          (a, b) =>
            (a.duty?.type || "~").localeCompare(b.duty?.type || "~") ||
            a.label.localeCompare(b.label),
        );
      }
      return new Map(sorted);
    }
    for (const i of hits) {
      const k = /[a-z]/i.test(i.name[0]) ? i.name[0].toUpperCase() : "#";
      add(k, k, i);
    }
    return groups;
  }

  function render() {
    const q = input.value;
    const terms = q.toLowerCase().split(/\s+/).filter(Boolean);
    const hits = items.filter((i) => terms.every((t) => i.hay.includes(t)));

    main.replaceChildren();

    // Pinned sections only when not searching, so search results stay clean
    if (!terms.length) {
      section(
        "★ FAVORITES",
        items.filter((i) => favs.has(i.href)),
        terms,
      );
      const byHref = new Map(items.map((i) => [i.href, i]));
      section(
        "🕘 RECENT",
        recents
          .map((r) => byHref.get(r))
          .filter(Boolean)
          .slice(0, 8),
        terms,
      );
    }

    const groups = groupsFor(hits);
    for (const [k, g] of groups)
      section(
        g.label,
        g.list,
        terms,
        "nb-" + k,
        sortMode === "exp" ? g.list.length : 0,
      );

    if (!hits.length)
      main.insertAdjacentHTML(
        "beforeend",
        `<div class="empty">Nothing matches “${esc(q)}” 😿</div>`,
      );

    // Jump bar: letters, or expansions in expansion mode
    if (sortMode === "exp") {
      az.innerHTML = [...groups.entries()]
        .map(([k, g]) => {
          const id = +k.slice(1);
          const short =
            id === 99 ? "Other" : shortExp(id, g.list[0].duty.exName);
          return `<a href="#nb-${k}" title="${esc(g.label)}">${esc(short)}</a>`;
        })
        .join("");
    } else {
      az.innerHTML = ["#", ..."ABCDEFGHIJKLMNOPQRSTUVWXYZ"]
        .map(
          (k) =>
            `<a href="#nb-${k}" class="${groups.has(k) ? "" : "off"}">${k}</a>`,
        )
        .join("");
    }
    if (status)
      az.insertAdjacentHTML(
        "beforeend",
        `<span class="status">${esc(status)}</span>`,
      );

    count.textContent = `${hits.length} / ${items.length}`;
    viewBtn.textContent = view === "grid" ? "☰ List" : "▦ Grid";
    sortBtn.textContent = sortMode === "az" ? "🗺 Expansion" : "🔤 A–Z";

    cards = [...main.querySelectorAll(".card")];
    select(terms.length && cards.length ? 0 : -1, false);
  }

  /* ---------- selection & actions ---------- */
  function select(n, scroll = true) {
    cards[sel]?.classList.remove("sel");
    sel = Math.max(-1, Math.min(n, cards.length - 1));
    const c = cards[sel];
    if (c) {
      c.classList.add("sel");
      if (scroll) c.scrollIntoView({ block: "nearest", behavior: "smooth" });
    }
  }

  function columns() {
    const c = cards[Math.max(sel, 0)];
    if (!c) return 1;
    return getComputedStyle(c.parentElement).gridTemplateColumns.split(" ")
      .length;
  }

  function rerenderKeepingSelection() {
    const keep = cards[sel]?.dataset.href;
    render();
    if (keep)
      select(
        cards.findIndex((c) => c.dataset.href === keep),
        false,
      );
  }

  function toggleFav(href) {
    favs.has(href) ? favs.delete(href) : favs.add(href);
    store.set("favs", [...favs]);
    rerenderKeepingSelection();
  }

  function remember(i) {
    recents = [i.href, ...recents.filter((h) => h !== i.href)].slice(0, 20);
    store.set("recents", recents);
  }

  function open(c, newTab) {
    if (!c) return;
    const i = items.find((x) => x.href === c.dataset.href);
    if (i) remember(i);
    newTab ? window.open(c.href, "_blank") : (location.href = c.href);
  }

  input.value = decodeURIComponent(
    location.hash.startsWith("#nb-") ? "" : location.hash.slice(1),
  );
  input.addEventListener("input", () => {
    history.replaceState(
      null,
      "",
      input.value ? "#" + encodeURIComponent(input.value) : location.pathname,
    );
    render();
  });

  viewBtn.addEventListener("click", () => {
    view = view === "grid" ? "list" : "grid";
    store.set("view", view);
    root.className = view;
    viewBtn.textContent = view === "grid" ? "☰ List" : "▦ Grid";
  });

  root.querySelector("#nbOff").addEventListener("click", () => {
    store.set("off", true);
    location.reload();
  });

  sortBtn.addEventListener("click", () => {
    sortMode = sortMode === "az" ? "exp" : "az";
    store.set("sort", sortMode);
    rerenderKeepingSelection();
  });

  document.addEventListener("keydown", (e) => {
    if (e.ctrlKey || e.altKey || e.metaKey) return;
    const typing = document.activeElement === input;
    const k = e.key;

    if (k === "/" && !typing) {
      e.preventDefault();
      input.focus();
      input.select();
      return;
    }
    if (k === "Escape") {
      if (input.value) {
        input.value = "";
        input.dispatchEvent(new Event("input"));
      } else input.blur();
      return;
    }
    if (k === "Enter" && cards[sel]) {
      e.preventDefault();
      open(cards[sel], e.shiftKey);
      return;
    }
    if (k === "ArrowDown") {
      e.preventDefault();
      select(sel + (view === "grid" ? columns() : 1));
      return;
    }
    if (k === "ArrowUp") {
      e.preventDefault();
      select(sel - (view === "grid" ? columns() : 1));
      return;
    }

    if (typing) return; // letters go to the search box from here on
    const lk = k.toLowerCase();
    if (k === "ArrowRight") {
      e.preventDefault();
      select(sel + 1);
    } else if (k === "ArrowLeft") {
      e.preventDefault();
      select(sel - 1);
    } else if (lk === "f" && cards[sel]) toggleFav(cards[sel].dataset.href);
    else if (lk === "w" && cards[sel])
      cards[sel].querySelector(".wiki").click();
    else if (lk === "s") sortBtn.click();
    else if (lk === "v") viewBtn.click();
    else if (k === "Backspace" && parts.length > 1) location.href = "../";
    else if (k.length === 1 && /\S/.test(k)) input.focus(); // start typing anywhere to search
  });

  // Right-click the sort button to force-refresh the duty data (e.g. after a new patch)
  sortBtn.addEventListener("contextmenu", (e) => {
    e.preventDefault();
    fetchDuties(true);
  });

  function fetchDuties(force) {
    status = "loading duty data…";
    render();
    loadDuties(force)
      .then((rows) => {
        const hit = applyDuties(rows);
        status = `${hit}/${items.length} matched to duties`;
      })
      .catch((err) => {
        console.warn("[amixan browser] duty data failed:", err);
        status = "duty data unavailable (A–Z still works)";
      })
      .finally(rerenderKeepingSelection);
  }

  render();
  input.focus();
  fetchDuties(false);
})();
