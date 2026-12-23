import { useState, useRef, useEffect } from "react";
import { initialPreferences, decodeBackgroundImage } from "./preferences.ts";
import type { WorkbenchPreferences } from "./preferences.ts";
import { createDiagnosticProblem } from "./diagnostics.ts";
import type { DiagnosticProblem } from "./diagnostics.ts";
import {
  NATIVE_BACKGROUND_BYTES,
  persistenceErrorMessage,
} from "./persistence.ts";
import type {
  DocumentSnapshot,
  createWorkbenchPersistence,
} from "./persistence.ts";

export function useWorkbenchPreferences(
  persistence: ReturnType<typeof createWorkbenchPersistence>,
) {
  const [preferences, setPreferences] = useState(initialPreferences);
  const [preferencesReady, setPreferencesReady] = useState(false);
  const [preferencesFailed, setPreferencesFailed] = useState(false);
  const [preferencesSaving, setPreferencesSaving] = useState(false);
  const [preferencesError, setPreferencesError] = useState("");
  const [preferenceDiagnostic, setPreferenceDiagnostic] =
    useState<DiagnosticProblem | null>(null);
  const preferencesSnapshot =
    useRef<DocumentSnapshot<WorkbenchPreferences> | null>(null);
  const preferencesBusy = useRef(false);
  const preferencesRead = useRef(0);
  const [failedBackground, setFailedBackground] = useState<string | null>(null);
  async function loadPreferences() {
    if (preferencesBusy.current) return;
    preferencesBusy.current = true;
    setPreferencesSaving(true);
    const request = ++preferencesRead.current;
    try {
      const loaded = await persistence.preferences.read();
      const dataUrl = loaded.value.appearance.backgroundImage;
      const decoded =
        dataUrl === null ||
        (await decodeBackgroundImage(
          dataUrl,
          persistence.native ? NATIVE_BACKGROUND_BYTES : undefined,
        ));
      if (request !== preferencesRead.current) return;
      preferencesSnapshot.current = loaded;
      setPreferences(loaded.value);
      setFailedBackground(decoded ? null : dataUrl);
      setPreferencesFailed(false);
      setPreferencesError("");
      setPreferencesReady(true);
    } catch (error) {
      if (request !== preferencesRead.current) return;
      preferencesSnapshot.current = null;
      setPreferencesFailed(true);
      setPreferencesError(persistenceErrorMessage(error));
      setPreferenceDiagnostic(createDiagnosticProblem("preferences", error));
    } finally {
      if (request === preferencesRead.current) {
        preferencesBusy.current = false;
        setPreferencesSaving(false);
      }
    }
  }
  async function commitPreferences(
    next: WorkbenchPreferences,
  ): Promise<boolean> {
    const previous = preferencesSnapshot.current;
    if (!previous || preferencesBusy.current) return false;
    preferencesBusy.current = true;
    setPreferencesSaving(true);
    try {
      const saved = await persistence.preferences.write(previous, next);
      preferencesSnapshot.current = saved;
      setPreferences(saved.value);
      setPreferencesFailed(false);
      setPreferencesError("");
      if (saved.value.appearance.backgroundImage !== failedBackground)
        setFailedBackground(null);
      return true;
    } catch (error) {
      setPreferencesFailed(true);
      setPreferencesError(persistenceErrorMessage(error));
      setPreferenceDiagnostic(createDiagnosticProblem("preferences", error));
      return false;
    } finally {
      preferencesBusy.current = false;
      setPreferencesSaving(false);
    }
  }

  useEffect(() => {
    void loadPreferences();
    return () => {
      preferencesRead.current++;
      preferencesBusy.current = false;
    };
  }, [persistence]);
  return {
    preferences,
    preferencesReady,
    preferencesFailed,
    preferencesSaving,
    preferencesError,
    preferenceDiagnostic,
    failedBackground,
    setFailedBackground,
    loadPreferences,
    commitPreferences,
    canSavePreferences: Boolean(preferencesSnapshot.current),
  };
}
