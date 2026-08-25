const { IPC_CHANNELS } = require("../../shared/ipcContract");

function registerHandlers(registry, services) {
  const { workGraphService, workGraphPersistenceService } = services;
  registry.register("work-graph", IPC_CHANNELS.invoke.queryWorkGraph, {
    handler: async (_event, request) => workGraphService.query(request),
  });
  registry.register("work-graph", IPC_CHANNELS.invoke.dispatchWorkGraph, {
    handler: async (_event, command) => {
      const result = workGraphService.dispatch(command);
      workGraphPersistenceService.save();
      return result;
    },
  });
}

module.exports = { registerHandlers };
