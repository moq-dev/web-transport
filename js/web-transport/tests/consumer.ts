import Session, {
	install,
	type Request,
	type RequestAcceptOptions,
	Server,
	type ServerOptions,
	type SessionOptions,
	type SocketAddress,
	type TransportOptions,
} from "@moq/web-transport";

const transport: TransportOptions = { idleTimeout: 60_000, keepAliveInterval: 10_000 };
export const options: SessionOptions = { protocols: ["runtime-test"], ...transport };
export const serverOptions: ServerOptions = { idleTimeout: 0, handshakeTimeout: 5_000 };
export const bind = (cert: Buffer, key: Buffer): Server => Server.bind("[::]:4443", cert, key, serverOptions);
export const connect = (url: string): WebTransport => new Session(url, options);
export const accept = async (server: Server): Promise<WebTransport | null> => {
	const request: Request | null = await server.accept();
	return request ? request.ok() : null;
};
export const acceptProtocol = async (request: Request): Promise<Session> => {
	const protocols: readonly string[] = request.protocols;
	const accept: RequestAcceptOptions = { protocol: protocols[0] };
	return request.ok(accept);
};
export const addresses = (server: Server, request: Request, session: Session): (SocketAddress | undefined)[] => {
	const local: SocketAddress = server.localAddress;
	const remote: SocketAddress = request.remoteAddress;
	const live: SocketAddress | undefined = session.remoteAddress;
	return [local, remote, live];
};
export { install };
