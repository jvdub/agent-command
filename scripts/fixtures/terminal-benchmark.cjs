const readline = require("node:readline");

const input = readline.createInterface({ input: process.stdin });
let workload;
console.log("BENCH-PROMPT>");
input.on("line", (line) => {
  if (line === "probe") {
    console.log(workload ? "BENCH-ECHO-LOADED>" : "BENCH-ECHO-IDLE>");
  }
  if (line === "burst" && !workload) {
    const started = performance.now();
    let sequence = 0;
    console.log("BENCH-BURST>");
    workload = setInterval(() => {
      for (let index = 0; index < 4; index++) {
        console.log(`BENCH-${sequence++} ${"0123456789abcdef".repeat(3)}`);
      }
      if (performance.now() - started >= 8000) {
        clearInterval(workload);
        workload = undefined;
        console.log("BENCH-DONE>");
      }
    }, 50);
  }
  if (line === "quit") {
    clearInterval(workload);
    console.log("BENCH-QUIT>");
    input.close();
    process.stdin.pause();
  }
});
