// Follow the package entry points so re-exports and default exports are checked at their definitions.
import { relative } from "node:path";
import * as ts from "typescript/ast";
import {
	API,
	isClassOrInterfaceType,
	isIntersectionType,
	isTypeReference,
	isUnionType,
	SymbolFlags,
	type Type,
} from "typescript/async";
import { workspaces } from "../../package.json";

const entries = workspaces.map((dir) => `${dir}/src/index.ts`);
await using api = new API();
await using program = await api.createProgram(entries, { types: [] });
const { checker } = program.getProject();
const roots = workspaces.map((dir) => program.getCanonicalFileName(`${program.getCurrentDirectory()}/${dir}/src/`));
const seen = new Set<ts.Node>();
const seenTypes = new Set<number>();

// A field or return type can expose a class without re-exporting its name (e.g. Session.datagrams).
async function checkType(type: Type) {
	if (seenTypes.has(type.id)) return;
	seenTypes.add(type.id);
	if (isUnionType(type) || isIntersectionType(type)) {
		for (const part of await type.getTypes()) await checkType(part);
		return;
	}
	if (isTypeReference(type)) {
		for (const arg of await checker.getTypeArguments(type)) await checkType(arg);
	} else if (!isClassOrInterfaceType(type)) return;
	const symbol = await type.getSymbol();
	for (const handle of symbol?.declarations ?? []) {
		if (!roots.some((root) => handle.path.startsWith(root))) continue;
		const declaration = await handle.resolve();
		if (!declaration) throw new Error(`Unresolved type in ${handle.path}`);
		await check(declaration);
	}
}

async function check(node: ts.Declaration) {
	if (seen.has(node)) return;
	seen.add(node);
	const name = ts.getNameOfDeclaration(node);
	if (name && ts.isPrivateIdentifier(name)) return;
	if (ts.getCombinedModifierFlags(node) & (ts.ModifierFlags.Private | ts.ModifierFlags.Protected)) return;
	if (ts.isClassStaticBlockDeclaration(node)) return;
	if (ts.isFunctionLikeDeclaration(node) && node.body && (await checker.isImplementationOfOverload(node))) return;

	if (!ts.getJSDocCommentsAndTags(node).some((doc) => ts.getTextOfJSDocComment(doc.comment)?.trim())) {
		const file = node.getSourceFile();
		const { line } = file.getLineAndCharacterOfPosition(node.getStart());
		console.error(
			`${relative(".", file.fileName)}:${line + 1}: missing TSDoc for ${name?.getText() ?? ts.SyntaxKind[node.kind]}`,
		);
		process.exitCode = 1;
	}
	if (ts.isClassLikeDeclaration(node) || ts.isInterfaceDeclaration(node) || ts.isEnumDeclaration(node)) {
		for (const member of node.members) await check(member);
	} else if (ts.isTypeAliasDeclaration(node) && ts.isTypeLiteralNode(node.type)) {
		for (const member of node.type.members) await check(member);
	} else if (ts.isFunctionLike(node)) {
		for (const param of node.parameters) {
			if (ts.isParameterPropertyDeclaration(param, node)) await check(param);
			else await checkType(await checker.getTypeAtLocation(param));
		}
		await checkType(await checker.getReturnTypeOfSignature(await checker.getSignatureFromDeclaration(node)));
	} else {
		await checkType(await checker.getTypeAtLocation(node));
	}
}

for (const [index, module] of (await checker.getSymbolOfSourceFile(entries)).entries()) {
	const entry = entries[index];
	if (!module) throw new Error(`Expected a module at ${entry}`);
	for (const symbol of await checker.getExportsOfModule(module)) {
		const target = symbol.flags & SymbolFlags.Alias ? await checker.getAliasedSymbol(symbol) : symbol;
		if (!target.declarations.length) throw new Error(`Unresolved export ${symbol.name} in ${entry}`);
		for (const handle of target.declarations) {
			const declaration = await handle.resolve();
			if (!declaration) throw new Error(`Unresolved declaration for ${symbol.name} in ${entry}`);
			await check(declaration);
		}
	}
}
