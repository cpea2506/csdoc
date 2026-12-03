// Replaces rustdoc's `stringdex` loader (the `data-stringdex-js` file).
// rustdoc's main.js queues "load the search script" in `window.StringdexOnload`, then
// loads this file. csdoc's index is plain JSON, so all we do is run the queued callbacks.
(function () {
  "use strict";
  const queued = Array.isArray(window.StringdexOnload)
    ? window.StringdexOnload
    : [];
  // Later callers run immediately instead of waiting in the queue.
  window.StringdexOnload = { push: (callback) => callback() };
  queued.forEach((callback) => callback());
})();
