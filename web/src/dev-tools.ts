import { E2E_MODE } from "../dev-tools.ts";

/**
 * 開発用の UI を出すか。ビルドのときに定数になるので、本番のビルドでは開発用のコードが落ちる。
 * 決め方は ../dev-tools.ts の devToolsEnabled と同じである。
 */
export const DEV_TOOLS: boolean = import.meta.env.DEV || import.meta.env.MODE === E2E_MODE;
