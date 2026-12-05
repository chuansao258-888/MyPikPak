import { useEffect, useState } from "react";
import { readCollectionPrefs, type CollectionPreferences } from "../collectionPreferences";

export function useCollectionPreferences(key: string) {
  const [state, setState] = useState(() => ({ key, value: readCollectionPrefs(key) }));
  const preferences = state.key === key ? state.value : readCollectionPrefs(key);
  useEffect(() => {
    if (state.key !== key) return;
    try { localStorage.setItem(key, JSON.stringify(state.value)); } catch { /* Preferences remain in memory when storage is unavailable. */ }
  }, [key, state]);
  const updatePreferences = (update: (current: CollectionPreferences) => CollectionPreferences) => setState({ key, value: update(preferences) });
  return { preferences, updatePreferences };
}
