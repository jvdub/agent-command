export function parseLaunchArguments(value: string): string[] {
  const source = value.trim();
  if (!source) return [];
  if (source.startsWith("[")) {
    const parsed: unknown = JSON.parse(source);
    if (Array.isArray(parsed) && parsed.every((argument) => typeof argument === "string")) return parsed;
    throw new Error("Arguments must be strings");
  }
  const result: string[] = [];
  let argument = "";
  let quote = "";
  let started = false;
  for (let index = 0; index < source.length; index++) {
    const character = source[index];
    if (character === "\\" && quote && source[index + 1] === quote) {
      argument += source[++index];
    } else if (character === quote) {
      quote = "";
    } else if (!quote && (character === '"' || character === "'")) {
      quote = character;
      started = true;
    } else if (!quote && /\s/.test(character)) {
      if (started) result.push(argument);
      argument = "";
      started = false;
    } else {
      argument += character;
      started = true;
    }
  }
  if (quote) throw new Error("Close the quoted argument before starting the session.");
  if (started) result.push(argument);
  return result;
}
