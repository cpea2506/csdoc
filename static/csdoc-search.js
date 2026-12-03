// csdoc search, loaded by rustdoc's main.js in place of rustdoc's search.js.
// It reads csdoc's index (search.index/root.js -> window.searchIndex) and renders
// results with rustdoc's markup, so rustdoc's stylesheet, tabs and keyboard
// handling apply unchanged.
(function () {
  "use strict";
  const state = window.searchState;

  if (!state) {
    return;
  }

  // Kind codes from render.rs (search_index): [search filter name, rustdoc class, label].
  const KINDS = [
    ["namespace", "mod", "namespace"],
    ["class", "struct", "class"],
    ["struct", "struct", "struct"],
    ["interface", "trait", "interface"],
    ["enum", "enum", "enum"],
    ["delegate", "type", "delegate"],
    ["record", "struct", "record"],
    ["ctor", "method", "constructor"],
    ["method", "method", "method"],
    ["property", "method", "property"],
    ["field", "structfield", "field"],
    ["event", "structfield", "event"],
    ["operator", "method", "operator"],
  ];
  const MEMBER_KINDS = new Set([
    "ctor",
    "method",
    "property",
    "field",
    "event",
    "operator",
  ]);
  const MAX_RESULTS = 200;
  const root = window.rootPath || "";

  const escapeHtml = (text) =>
    String(text)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");

  // `List<Dictionary<K,V>>` -> `List`: repeat until no generic arguments are left.
  const stripGenerics = (text) => {
    let previous;
    do {
      previous = text;
      text = text.replace(/<[^<>]*>/g, "");
    } while (text !== previous);
    return text;
  };

  // The index is a set of arrays (see `search_index` in render.rs):
  //   types:   [kindCode, namespaceIndex, name, url, description]
  //   members: [kindCode, typeIndex, name, anchor]
  const NAMESPACE_KIND = 0;

  let typeKeys = null;
  let memberKeys = null;

  // Lowercased search keys, built once when the index has loaded.
  function prepare() {
    const index = window.searchIndex;
    typeKeys = index.t.map(([kindCode, namespaceIndex, name]) => {
      const plain = stripGenerics(name).toLowerCase();
      const namespace = (index.ns[namespaceIndex] || "").toLowerCase();
      return {
        last: plain.split(".").pop(),
        full: kindCode === NAMESPACE_KIND ? plain : namespace + "." + plain,
      };
    });
    memberKeys = index.m.map(([, , name]) => name.toLowerCase());
  }

  // Lower is better: 0 exact, 1 prefix, 2+ contained (earlier is better), -1 no match.
  function score(name, query) {
    if (name === query) {
      return 0;
    }

    if (name.startsWith(query)) {
      return 1;
    }

    const position = name.indexOf(query);
    return position > 0 ? 2 + Math.min(position, 20) / 100 : -1;
  }

  function search(rawQuery) {
    const index = window.searchIndex;
    let query = rawQuery.trim().toLowerCase();
    let kindFilter = null;

    // A leading `class:` or `method:` limits the search to that kind.
    const filter = query.match(/^([a-z]+):\s*(.*)$/);

    if (filter && KINDS.some((kind) => kind[0] === filter[1])) {
      kindFilter = filter[1];
      query = filter[2];
    }

    query = stripGenerics(query).replace(/\s+/g, "").replace(/::/g, ".");

    if (!query) {
      return [];
    }

    // `list.add` searches for `add` inside types that match `list`.
    const lastDot = query.lastIndexOf(".");
    const pathPrefix = lastDot > 0 ? query.slice(0, lastDot) : "";
    const name = lastDot > 0 ? query.slice(lastDot + 1) : query;
    const results = [];

    for (let i = 0; i < index.t.length; i++) {
      const [kindCode, namespaceIndex, typeName, url, description] = index.t[i];
      const kind = KINDS[kindCode];

      if (kindFilter && kind[0] !== kindFilter) {
        continue;
      }

      const key = typeKeys[i];
      let rank;

      if (kindCode === NAMESPACE_KIND) {
        rank = score(key.full, query);

        if (rank < 0) {
          rank = score(key.last, query);
        }
      } else {
        if (pathPrefix && !key.full.includes(pathPrefix)) {
          continue;
        }

        rank = score(key.last, name || key.last);

        if (rank < 0 && lastDot < 0 && key.full.includes(query)) {
          rank = 3;
        }
      }

      if (rank < 0) {
        continue;
      }

      const namespacePath =
        kindCode === NAMESPACE_KIND
          ? typeName.includes(".")
            ? typeName.slice(0, typeName.lastIndexOf(".") + 1)
            : ""
          : index.ns[namespaceIndex] + ".";
      const shownName =
        kindCode === NAMESPACE_KIND
          ? typeName.slice(namespacePath.length)
          : typeName;

      results.push({
        rank: rank + typeName.length / 1000,
        kind,
        path: namespacePath,
        name: shownName,
        href: root + url,
        description,
      });
    }

    if (!kindFilter || MEMBER_KINDS.has(kindFilter)) {
      for (let i = 0; i < index.m.length; i++) {
        const [kindCode, typeIndex, memberName, anchor] = index.m[i];
        const kind = KINDS[kindCode];

        if (kindFilter && kind[0] !== kindFilter) {
          continue;
        }

        // Members match on exact or prefix only.
        let rank = score(memberKeys[i], name);

        if (rank < 0 || rank > 1.5) {
          continue;
        }

        const ownerKey = typeKeys[typeIndex];
        const matchesPrefix =
          ownerKey.full.endsWith(pathPrefix) ||
          ownerKey.last.includes(pathPrefix);

        if (pathPrefix && !matchesPrefix) {
          continue;
        }

        // `list.add`: put members of the exact type `list` first.
        const isExactOwner =
          ownerKey.last === pathPrefix ||
          ownerKey.full.endsWith("." + pathPrefix);

        if (pathPrefix && isExactOwner) {
          rank -= 0.4;
        }

        const owner = index.t[typeIndex];
        const [, ownerNamespaceIndex, ownerName, ownerUrl] = owner;
        results.push({
          rank: rank + 0.5 + memberName.length / 1000,
          kind,
          path: index.ns[ownerNamespaceIndex] + "." + ownerName + ".",
          name: memberName,
          href: root + ownerUrl + "#" + anchor,
          description: "",
        });
      }
    }

    results.sort((a, b) => a.rank - b.rank);
    return results.slice(0, MAX_RESULTS);
  }

  // Long paths like `System.Collections.Generic.Dictionary<TKey,TValue>.KeyCollection` wrap
  // at the dots and commas instead of in the middle of a word.
  function breakable(text) {
    return escapeHtml(text).replace(/([.,])/g, "$1<wbr>");
  }

  function render(rawQuery) {
    const output = state.outputElement();

    if (!output) {
      return;
    }

    const results = search(rawQuery);
    let rows = "";
    for (const result of results) {
      const [, cssClass, label] = result.kind;
      rows +=
        `<a class="result-${cssClass}" href="${escapeHtml(result.href)}"><span class="result-name">` +
        `<span class="typename">${label}</span><div class="path">${breakable(result.path)}<span class="${cssClass}">${breakable(result.name)}</span></div>` +
        `</span><div class="desc">${escapeHtml(result.description)}</div></a>`;
    }

    const count =
      results.length >= MAX_RESULTS ? MAX_RESULTS + "+" : results.length;
    const body = results.length
      ? `<ul class="search-results active">${rows}</ul>`
      : `<div class="search-failed active">No results :(<br/>Try a shorter query, a dotted path like <code>list.add</code>, or a kind filter such as <code>class:</code>.</div>`;

    output.innerHTML = `<div id="search-tabs"><button class="selected">In Names<span class="count">&nbsp;(${count})&nbsp;</span></button></div><div id="results">${body}</div>`;
    const switcher = document.querySelector(".search-switcher");

    if (switcher) {
      switcher.textContent = "Search results";
    }

    state.showResults();
    document.title = `"${rawQuery.trim()}" Search - .NET`;

    // Keep the query in the address bar. This throws on `file://` pages, which is fine.
    try {
      const url = new URL(window.location.href);
      url.searchParams.set("search", rawQuery);
      history.replaceState(null, "", url);
    } catch {
      // Not allowed here; the search still works.
    }
  }

  // The index loads asynchronously; wait for it, then run `callback`.
  function whenIndex(callback) {
    if (window.searchIndex) {
      if (!typeKeys) {
        prepare();
      }

      callback();
    } else {
      setTimeout(() => whenIndex(callback), 25);
    }
  }

  const input = state.inputElement();

  if (!input) {
    return;
  }

  document
    .querySelectorAll(".search-form.loading")
    .forEach((form) => form.classList.remove("loading"));

  if (input.form) {
    input.form.addEventListener("submit", (event) => event.preventDefault());
  }

  let timer = null;
  const run = () => {
    const query = input.value;

    if (!query.trim()) {
      state.hideResults();
      return;
    }
    whenIndex(() => render(query));
  };
  input.addEventListener("input", () => {
    clearTimeout(timer);
    timer = setTimeout(run, 100);
  });
  // Enter opens the first result; the arrow keys move between results.
  input.addEventListener("keydown", (event) => {
    const first = document.querySelector("#results .search-results a");
    if (event.key === "Enter" && first) {
      event.preventDefault();
      window.location.href = first.href;
    } else if (event.key === "ArrowDown" && first) {
      event.preventDefault();
      first.focus();
    }
  });
  state.containerElement().addEventListener("keydown", (event) => {
    const link =
      event.target.closest && event.target.closest(".search-results a");

    if (!link) {
      return;
    }

    if (event.key === "ArrowDown" && link.nextElementSibling) {
      event.preventDefault();
      link.nextElementSibling.focus();
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      (link.previousElementSibling || input).focus();
    }
  });

  const params = state.getQueryStringParams();

  if (!input.value && params.search) {
    input.value = params.search;
  }

  if (input.value) {
    run();
  }
})();
