(() => {
  const columns = {elapsed:'経過', turn:'ターン', side:'使用者', action:'行動', card:'カード名'};
  const key = 'match-notes.log-columns.hidden.v1';
  const hidden = new Set();
  try {
    const saved = JSON.parse(localStorage.getItem(key));
    if (Array.isArray(saved)) for (const id of saved) if (Object.hasOwn(columns, id)) hidden.add(id);
  } catch { /* Default to all columns when settings cannot be read. */ }

  const dialog = document.getElementById('logColumns');
  for (const [id, name] of Object.entries(columns)) {
    const label = document.createElement('label');
    const box = document.createElement('input');
    box.type = 'checkbox';
    box.checked = !hidden.has(id);
    document.documentElement.classList.toggle('lc-hide-' + id, !box.checked);
    box.addEventListener('change', () => {
      if (box.checked) hidden.delete(id); else hidden.add(id);
      document.documentElement.classList.toggle('lc-hide-' + id, !box.checked);
      try { localStorage.setItem(key, JSON.stringify([...hidden])); } catch { /* Still apply in this window. */ }
    });
    label.append(box, name);
    document.getElementById('lcOptions').append(label);
  }
  for (const button of document.querySelectorAll('[data-log-columns]')) {
    button.addEventListener('click', () => dialog.showModal());
  }
})();
