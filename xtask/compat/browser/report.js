// Local WPT reporter. Preserve both the harness status and each subtest status.
add_completion_callback(function (tests, status) {
  const trace = document.createElement("p");
  trace.id = "trace";
  trace.textContent = "wpt-" + status.status + "-" + tests.map(t => t.status).join(",");
  document.body.appendChild(trace);
});
