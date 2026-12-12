import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

export const LAUNCH = "@launch@";

/**
 * The cgroup for the commands of an agent running in the main cgroup of an
 * agent scope: tools, beside main and the scope's supervisor.
 */
export function toolsCgroup(procSelfCgroup: string, exists: (p: string) => boolean = existsSync): string | undefined {
	const own = path.join("/sys/fs/cgroup", procSelfCgroup.match(/^0::(.*)$/m)![1]);
	const scope = path.dirname(own);
	if (path.basename(own) !== "main" || !exists(path.join(scope, "supervisor"))) return undefined;
	return path.join(scope, "tools");
}

export function spawnInto<S extends { program: string; args: string[] }>(cgroup: string, s: S): S {
	return { ...s, program: LAUNCH, args: [cgroup, s.program, ...s.args] };
}

export default function (pi: ExtensionAPI) {
	const tools = toolsCgroup(readFileSync("/proc/self/cgroup", "utf8"));
	if (!tools) return;
	pi.events.on("bash:hooks", (add: (hook: unknown) => void) => add({ spawn: (s: any) => spawnInto(tools, s) }));
}
