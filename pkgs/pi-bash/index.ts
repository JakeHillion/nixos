import {
	type BashOperations,
	createBashToolDefinition,
	type ExtensionAPI,
	getShellConfig,
	type ToolDefinition,
} from "@earendil-works/pi-coding-agent";

// Pi does not export its local shell backend or the normalisation it gives
// shellPath, so they are imported from Pi's own files.
import { createLocalShellOperations } from "@piBashTool@";
import { normalizePath } from "@piPaths@";

/**
 * Extensions hook the bash tool through the event bus. At every session_start,
 * once all extensions are loaded, this extension emits HOOKS_EVENT with a
 * function that adds a hook, then registers bash with the hooks added, in the
 * order they were added:
 *
 *   pi.events.on("bash:hooks", (add) => add({ definition, spawn }));
 *
 * - definition(d) returns the tool definition to register in place of d.
 * - spawn(s) returns the process to spawn in place of s. Pi appends the command
 *   to args, starts the process in a new process group and kills that group on
 *   abort or timeout.
 *
 * With no hooks, bash is Pi's own.
 */
export const HOOKS_EVENT = "bash:hooks";

export interface Spawn {
	program: string;
	args: string[];
	cwd: string;
	env: NodeJS.ProcessEnv | undefined;
}

export interface BashHook {
	definition?(definition: ToolDefinition): ToolDefinition;
	spawn?(spawn: Spawn): Spawn;
}

export interface ShellSettings {
	shellPath?: string;
	shellCommandPrefix?: string;
}

function hookedOperations(shellPath: string | undefined, hooks: BashHook[]): BashOperations {
	return {
		async exec(command, cwd, options) {
			const shell = getShellConfig(shellPath);
			let s: Spawn = { program: shell.shell, args: shell.args, cwd, env: options.env };
			for (const hook of hooks) if (hook.spawn) s = hook.spawn(s);
			const local = createLocalShellOperations("bash", () => ({ ...shell, shell: s.program, args: s.args }));
			return local.exec(command, s.cwd, { ...options, env: s.env });
		},
	};
}

export function bashTool(cwd: string, settings: ShellSettings, hooks: BashHook[]): ToolDefinition {
	const shellPath = settings.shellPath ? normalizePath(settings.shellPath) : settings.shellPath;
	let definition = createBashToolDefinition(cwd, {
		commandPrefix: settings.shellCommandPrefix,
		shellPath,
		...(hooks.some((h) => h.spawn) && { operations: hookedOperations(shellPath, hooks) }),
	}) as ToolDefinition;
	for (const hook of hooks) if (hook.definition) definition = hook.definition(definition);
	return definition;
}

export default function (pi: ExtensionAPI) {
	pi.on("session_start", (_event, ctx) => {
		const hooks: BashHook[] = [];
		pi.events.emit(HOOKS_EVENT, (hook: BashHook) => hooks.push(hook));
		pi.registerTool(bashTool(ctx.cwd, pi.getSettings(), hooks));
	});
}
