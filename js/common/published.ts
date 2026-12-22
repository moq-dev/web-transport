import { spawnSync } from "node:child_process";

/** Whether npm already has this exact version, whatever the `latest` tag points at. */
export function published(name: string, version: string): boolean {
	const view = spawnSync("npm", ["view", `${name}@${version}`, "version"], { encoding: "utf8" });
	// A failed lookup counts as unpublished: npm refuses a duplicate publish, so a wrong guess fails the release.
	return view.status === 0 && view.stdout.trim() === version;
}
