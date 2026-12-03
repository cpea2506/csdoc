// csdoc additions to rustdoc's main.js:
//  1. "Copy item path" uses C#'s `.` separator instead of Rust's `::`.
//  2. Type pages list the other items of their namespace in the sidebar.
(function () {
  "use strict";

  const copy = document.getElementById("copy-path");
  if (copy) {
    copy.onclick = () => {
      const heading = document.querySelector("#main-content .main-heading");
      if (!heading) return;
      const crumbs = heading.querySelector(".rustdoc-breadcrumbs");
      const name = heading.querySelector("h1 > span");
      let path = crumbs ? crumbs.textContent.replace(/\s+/g, "") : "";
      if (name) path += (path ? "." : "") + name.textContent;
      if (navigator.clipboard) navigator.clipboard.writeText(path);
      copy.classList.add("clicked");
      setTimeout(() => copy.classList.remove("clicked"), 1000);
    };
  }

  const nav = document.getElementById("rustdoc-modnav");
  if (!nav || !nav.dataset.csdocItems) return;
  // Kind -> [heading, rustdoc class]
  const KINDS = [
    ["class", "Classes", "struct"],
    ["record", "Records", "struct"],
    ["struct", "Structs", "struct"],
    ["interface", "Interfaces", "trait"],
    ["enum", "Enums", "enum"],
    ["delegate", "Delegates", "type"],
  ];
  const esc = (s) =>
    s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  const script = document.createElement("script");
  script.src = nav.dataset.csdocItems;
  script.onload = () => {
    const items = window.CSDOC_ITEMS || {};
    let html = "";
    for (const [kind, title, cls] of KINDS) {
      const list = items[kind];
      if (!list || !list.length) continue;
      html += `<h3><a href="index.html#${kind === "class" ? "classes" : kind + "s"}">${title}</a></h3><ul class="block ${cls}">`;
      for (const [name, file] of list) {
        const current = file === nav.dataset.current ? ' class="current"' : "";
        html += `<li${current}><a href="${file}">${esc(name)}</a></li>`;
      }
      html += "</ul>";
    }
    nav.insertAdjacentHTML("beforeend", html);
  };
  document.head.appendChild(script);
})();
