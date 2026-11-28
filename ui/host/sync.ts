import { invoke, listen } from "./index.js";

interface Identity {
  server: string;
  username: string;
}

interface Appearance {
  theme: "system" | "light" | "dark";
  listMode: boolean;
  compactHeader: boolean;
}

interface Resolution {
  revision: string;
  useRemote: boolean;
}

type SettingsResult =
  | { status: "uploaded" | "downloaded" | "upToDate" }
  | { status: "conflict"; revision: string };

type AttachmentResult =
  | { status: "synced"; uploaded: number; downloaded: number; records: number }
  | { status: "conflict"; revision: string; count: number };

interface AutomaticStatus {
  enabled: boolean;
  awaitingAccount: boolean;
  running: boolean;
  conflict: string | null;
  error: string | null;
  lastSuccessAt: number | null;
}

export const syncHost = {
  privateStatus: (): Promise<Identity | null> => invoke("sync_private_status"),
  privateLogin: (credentials: Identity & { password: string }): Promise<Identity> =>
    invoke("sync_private_login", credentials),
  privateLogout: (): Promise<void> => invoke("sync_private_logout"),
  appearance: (initial: Appearance, change: Partial<Appearance> | null): Promise<Appearance> =>
    invoke("sync_appearance", { initial, change }),
  syncSettings: (resolution: Resolution | null): Promise<SettingsResult> =>
    invoke("sync_now", { resolution }),
  syncAttachments: (resolution: Resolution | null): Promise<AttachmentResult> =>
    invoke("sync_plugin_attachments", { resolution }),
  automatic: (enabled: boolean | null): Promise<AutomaticStatus> =>
    invoke("sync_auto", { enabled }),
  onAutomaticChanged: (handler: () => void): Promise<() => void> => listen("sync-auto-changed", handler),
};
