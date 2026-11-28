// Display data supplied by the WTools host to the ZTools renderer.
export interface IconSource {
  width: number
  url: string
}

export interface Command {
  id: string
  name: string
  path: string
  title: string
  type: string
  subType?: string
  featureCode?: string
  icon?: string
  iconSources?: IconSource[] | null
  pluginName?: string
  pluginTitle?: string
  pluginExplain?: string
  highlightRanges?: [number, number][]
  index: number
  pinnable: boolean
  pinned: boolean
}

export interface MainPushItem {
  id?: string
  text: string
  title?: string
  description?: string
  icon?: string
}

export interface MainPushGroup {
  featureKey: string
  featureExplain?: string
  featureIcon?: string
  pluginName: string
  pluginLogo?: string
  items: MainPushItem[]
}

// Development plugin namespaces belong to the Electron host.
export const isDevelopmentPluginName = (_name: string) => false
