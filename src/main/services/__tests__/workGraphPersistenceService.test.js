const fs = require("fs");
const os = require("os");
const path = require("path");
const { createWorkGraphPersistenceService } = require("../workGraphPersistenceService");
const { createWorkGraphService } = require("../workGraphService");

describe("Work Graph persistence", () => {
  test("atomically restores Initiatives after restart", () => {
    const directory = fs.mkdtempSync(path.join(os.tmpdir(), "work-graph-store-"));
    try {
      const app = { getPath: () => directory };
      const initiatives = new Map();
      const graph = createWorkGraphService({ initiatives });
      graph.dispatch({ type: "createInitiative", input: { title: "Persist me", desiredOutcome: "Survive restart" } });
      createWorkGraphPersistenceService({ app, initiatives }).save();

      const restored = new Map();
      const result = createWorkGraphPersistenceService({ app, initiatives: restored }).load();
      expect(result).toEqual({ loaded: 1, ignored: false });
      expect([...restored.values()][0]).toMatchObject({ title: "Persist me", desiredOutcome: "Survive restart" });
    } finally {
      fs.rmSync(directory, { recursive: true, force: true });
    }
  });
});
