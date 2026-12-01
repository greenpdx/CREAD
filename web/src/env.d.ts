/// <reference types="vite/client" />

// Where the page reaches its servers, from the `.env` at the repository's
// root; see `.env.example`.
interface ImportMetaEnv {
  readonly VITE_FLOW_SERVER?: string;
  readonly VITE_AWS_AGENT?: string;
}

declare module "*.vue" {
  import type { DefineComponent } from "vue";
  const component: DefineComponent<object, object, unknown>;
  export default component;
}
