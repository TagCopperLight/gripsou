
import type { Api } from "./routes";

export type Key = keyof Api;
export type Body<K extends Key> = Api[K] extends { body: infer B } ? B : undefined;
export type Query<K extends Key> = Api[K] extends { query: infer Q } ? Q : undefined;
export type Res<K extends Key> = Api[K]["res"];

type ParamNames<P extends string> = P extends `${string}:${infer N}/${infer Rest}`
  ? N | ParamNames<Rest>
  : P extends `${string}:${infer N}`
    ? N
    : never;

export type Params<K extends Key> = { [N in ParamNames<K>]: string };
