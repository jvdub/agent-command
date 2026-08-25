const fs = require("fs");
const path = require("path");

const WORK_GRAPH_SCHEMA_VERSION = 1;

function createWorkGraphPersistenceService({ app, initiatives }) {
  function storeFile() {
    return path.join(app.getPath("userData"), "work-graphs.json");
  }

  function save() {
    const target = storeFile();
    fs.mkdirSync(path.dirname(target), { recursive: true });
    const temporary = `${target}.tmp`;
    fs.writeFileSync(temporary, JSON.stringify({
      schemaVersion: WORK_GRAPH_SCHEMA_VERSION,
      initiatives: [...initiatives.values()],
    }, null, 2), "utf8");
    fs.renameSync(temporary, target);
  }

  function load() {
    const target = storeFile();
    if (!fs.existsSync(target)) return { loaded: 0, ignored: false };
    try {
      const parsed = JSON.parse(fs.readFileSync(target, "utf8"));
      if (parsed?.schemaVersion !== WORK_GRAPH_SCHEMA_VERSION || !Array.isArray(parsed?.initiatives)) {
        return { loaded: 0, ignored: true };
      }
      for (const initiative of parsed.initiatives) {
        if (initiative?.id) initiatives.set(initiative.id, initiative);
      }
      return { loaded: parsed.initiatives.length, ignored: false };
    } catch (error) {
      console.error("Failed to load Work Graphs:", error);
      return { loaded: 0, ignored: true, error: error.message };
    }
  }

  return { load, save, storeFile };
}

module.exports = { WORK_GRAPH_SCHEMA_VERSION, createWorkGraphPersistenceService };
