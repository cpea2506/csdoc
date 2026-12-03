// Stand-in for rustdoc's `stringdex` loader (the `data-stringdex-js` file).
// main.js queues "load the search script" in window.StringdexOnload and then loads
// this file; csdoc's index is plain JSON, so we just run the queue.
(function () {
  "use strict";
  const queued = Array.isArray(window.StringdexOnload)
    ? window.StringdexOnload
    : [];
  window.StringdexOnload = { push: (f) => f() };
  queued.forEach((f) => f());
})();
