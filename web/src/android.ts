/**
 * Bridge injected by the Lantern Android app (`window.LanternAndroid`).
 * It is undefined in desktop browsers and in the relay portal.
 */
export interface LanternAndroidBridge {
  isBackgroundEnabled(): boolean;
  isBackgroundRunning(): boolean;
  notificationsAllowed(): boolean;
  isBatteryOptimizationExempt(): boolean;
  isExactAlarmAllowed(): boolean;
  setBackgroundEnabled(enabled: boolean): void;
  openNotificationSettings(): void;
  openBatteryOptimizationSettings(): void;
  openExactAlarmSettings(): void;
}

declare global {
  interface Window {
    LanternAndroid?: LanternAndroidBridge;
  }
}

export function androidBridge(): LanternAndroidBridge | undefined {
  return typeof window === 'undefined' ? undefined : window.LanternAndroid;
}
