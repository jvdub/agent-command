const assert = require("assert");
const fs = require("fs");
const path = require("path");
const vm = require("vm");

const appSource = fs.readFileSync(
  path.join(__dirname, "..", "src", "renderer", "app.js"),
  "utf8",
);
const start = appSource.indexOf("function refreshVisibleUi()");
const end = appSource.indexOf("function scheduleUiRefresh()", start);
assert(start >= 0 && end > start, "refreshVisibleUi must remain extractable");
const refreshSource = appSource.slice(start, end);

let emptyViewCalls = 0;
const context = {
  activeSessionId: null,
  managedRunsViewController: { isActive: () => false },
  workGraphViewController: { isActive: () => true },
  renderSessionTabs() {},
  showEmptyView() {
    emptyViewCalls += 1;
  },
};

vm.runInNewContext(
  `
    ${refreshSource}
    refreshVisibleUi();
  `,
  context,
);

assert.equal(
  emptyViewCalls,
  0,
);
console.log("work-graph-refresh-ok");
