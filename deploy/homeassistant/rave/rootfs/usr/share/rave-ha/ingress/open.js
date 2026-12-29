// The link to Rave: its public address (the public_url option), else the
// host name this page was opened by with the port the Supervisor maps to
// Rave (config.js, written by rave-ha at start).
(function () {
  var c = window.raveHa || {};
  var link = document.getElementById("open");
  var url = c.url;
  if (!url && c.port) {
    var host = location.hostname.indexOf(":") >= 0 ? "[" + location.hostname + "]" : location.hostname;
    url = (c.scheme || "http") + "://" + host + ":" + c.port + "/";
  }
  if (!url) {
    document.getElementById("off").hidden = false;
    return;
  }
  link.href = url;
  link.hidden = false;
  document.getElementById("address").textContent = url;
})();
