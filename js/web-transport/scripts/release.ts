import { execSync } from "node:child_process";
import { existsSync, readdirSync } from "node:fs";
import { published } from "../../common/published.ts";

// Read package.json to get name and version
const pkg = JSON.parse(await Bun.file("package.json").text());
const { name, version } = pkg;

if (published(name, version)) {
	console.log(`${name}@${version} already published, skipping`);
	process.exit(0);
}

// Validate the JavaScript package before publishing any platform artifacts.
execSync("bun run build:js", { stdio: "inherit" });

// Move downloaded artifacts into the correct platform package directories
if (existsSync("artifacts")) {
	console.log("Moving artifacts...");
	execSync("bunx napi artifacts -d artifacts", { stdio: "inherit" });
}

// A partial version bump would ship this version against older binaries, so refuse it before publishing any.
const platforms = [];
for (const dir of readdirSync("npm")) {
	const pkgPath = `npm/${dir}/package.json`;
	if (!existsSync(pkgPath)) continue;
	const platform = JSON.parse(await Bun.file(pkgPath).text());
	const wanted = pkg.optionalDependencies[platform.name];
	if (platform.version !== version || wanted !== version) {
		throw new Error(`${platform.name}: version ${platform.version}, depended on as ${wanted}, expected ${version}`);
	}
	platforms.push({ dir, name: platform.name });
}

// Publish each platform-specific package first
for (const { dir, name } of platforms) {
	if (published(name, version)) {
		console.log(`${name}@${version} already published, skipping`);
		continue;
	}
	console.log(`Publishing ${dir}...`);
	execSync("npm publish --access public", {
		stdio: "inherit",
		cwd: `npm/${dir}`,
	});
}

// Publish the main package
console.log(`Publishing ${name}@${version}...`);
execSync("npm publish --access public", { stdio: "inherit" });
