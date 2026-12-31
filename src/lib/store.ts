import { useSyncExternalStore } from "react";

/** 最小的可订阅状态：整体替换，组件用 useStore 读取。 */
export class Store<T extends object> {
  private listeners = new Set<() => void>();
  constructor(private value: T) {}
  get = () => this.value;
  set = (patch: Partial<T>) => {
    this.value = { ...this.value, ...patch };
    this.listeners.forEach((f) => f());
  };
  subscribe = (f: () => void) => {
    this.listeners.add(f);
    return () => void this.listeners.delete(f);
  };
}

export function useStore<T extends object>(store: Store<T>): T {
  return useSyncExternalStore(store.subscribe, store.get);
}
