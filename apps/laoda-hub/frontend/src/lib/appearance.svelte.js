let saved = 'system';
try { saved = localStorage.getItem('hub-theme') || 'system'; } catch { /* Private mode. */ }
export const appearance = $state({ theme: saved, saved });
