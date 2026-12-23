import { workspaceMode, workspacePrefix } from '../utils/workspace';

export const CONFIG = {
  BACKEND_URL: `${workspacePrefix}/api`,
} as const;

export const THEME_STORAGE_KEY = 'theme';
export const BROWSE_PREF_STORAGE_KEY = `photo-viewer:browse-settings:v1${workspaceMode === 'culling' ? ':culling' : ''}`;
export const GPS_MAP_PREF_KEY = 'photo-viewer:gps-map-settings:v1';
export const GPS_CUSTOM_AIRCRAFT_LENGTH_KEY = 'photo-viewer:gps-custom-aircraft-length:v1';
export const LIVERY_PREF_KEY = 'photo-viewer:livery-prefs:v1';
