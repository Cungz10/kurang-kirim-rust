(() => {
  const MONTHS = [
    'Januari', 'Februari', 'Maret', 'April', 'Mei', 'Juni',
    'Juli', 'Agustus', 'September', 'Oktober', 'November', 'Desember',
  ];
  const WEEKDAYS = ['Sen', 'Sel', 'Rab', 'Kam', 'Jum', 'Sab', 'Min'];

  function parseIso(iso) {
    if (!iso || !/^\d{4}-\d{2}-\d{2}$/.test(iso)) return null;
    const [y, m, d] = iso.split('-').map(Number);
    const dt = new Date(y, m - 1, d);
    if (dt.getFullYear() !== y || dt.getMonth() !== m - 1 || dt.getDate() !== d) return null;
    return { y, m, d };
  }

  function toIso(y, m, d) {
    return `${y}-${String(m).padStart(2, '0')}-${String(d).padStart(2, '0')}`;
  }

  function formatDisplay(iso) {
    const p = parseIso(iso);
    if (!p) return '';
    return `${String(p.d).padStart(2, '0')}/${String(p.m).padStart(2, '0')}/${p.y}`;
  }

  function todayIso() {
    const n = new Date();
    return toIso(n.getFullYear(), n.getMonth() + 1, n.getDate());
  }

  const instances = [];

  document.querySelectorAll('[data-datepicker]').forEach((root) => {
    const hidden = root.querySelector('input[type="hidden"]');
    const trigger = root.querySelector('.datepicker-trigger');
    const textEl = root.querySelector('.datepicker-text');
    const clearBtn = root.querySelector('.datepicker-clear');
    const popover = root.querySelector('.glass-calendar');
    const titleEl = popover.querySelector('.cal-title');
    const daysEl = popover.querySelector('.cal-days');
    const weekdaysEl = popover.querySelector('.cal-weekdays');
    const prevBtn = popover.querySelector('[data-cal="prev"]');
    const nextBtn = popover.querySelector('[data-cal="next"]');
    const todayBtn = popover.querySelector('[data-cal="today"]');
    const actionCloseBtn = popover.querySelector('[data-cal="clear-or-close"]');
    const isRequired = root.dataset.required === 'true';
    const defaultValue = root.dataset.default || '';
    const placeholder = root.dataset.placeholder || 'Pilih tanggal';

    // Portal calendar popover to document.body so it always floats above every card/container
    document.body.appendChild(popover);

    weekdaysEl.innerHTML = WEEKDAYS.map((w) => `<span class="cal-weekday">${w}</span>`).join('');

    const initDate = parseIso(hidden.value) || parseIso(todayIso());
    let viewYear = initDate.y;
    let viewMonth = initDate.m;

    function syncDisplay() {
      const formatted = formatDisplay(hidden.value);
      textEl.textContent = formatted || placeholder;
      trigger.classList.toggle('is-placeholder', !formatted);
      if (clearBtn) {
        const showClear = !isRequired && Boolean(hidden.value);
        clearBtn.classList.toggle('hidden', !showClear);
        trigger.classList.toggle('has-clear', showClear);
      }
      if (isRequired && hidden.value) {
        trigger.setCustomValidity?.('');
      }
    }

    function positionPopover() {
      if (root.dataset.open !== 'true') return;
      const rect = trigger.getBoundingClientRect();
      const popRect = popover.getBoundingClientRect();
      const calW = popRect.width || 304;
      const calH = popRect.height || 330;

      let left = rect.left;
      if (left + calW > window.innerWidth - 12) {
        left = window.innerWidth - calW - 12;
      }
      left = Math.max(12, left);

      let top = rect.bottom + 8;
      if (top + calH > window.innerHeight - 12 && rect.top > calH + 16) {
        top = rect.top - calH - 8;
      }
      top = Math.max(12, top);

      popover.style.left = `${left}px`;
      popover.style.top = `${top}px`;
    }

    function renderGrid() {
      titleEl.textContent = `${MONTHS[viewMonth - 1]} ${viewYear}`;
      const selected = hidden.value;
      const today = todayIso();

      const firstDay = new Date(viewYear, viewMonth - 1, 1);
      const startOffset = (firstDay.getDay() + 6) % 7;
      const daysInMonth = new Date(viewYear, viewMonth, 0).getDate();
      const daysInPrev = new Date(viewYear, viewMonth - 1, 0).getDate();

      const cells = [];
      for (let i = startOffset - 1; i >= 0; i--) {
        const d = daysInPrev - i;
        const m = viewMonth === 1 ? 12 : viewMonth - 1;
        const y = viewMonth === 1 ? viewYear - 1 : viewYear;
        cells.push({ y, m, d, outside: true });
      }
      for (let d = 1; d <= daysInMonth; d++) {
        cells.push({ y: viewYear, m: viewMonth, d, outside: false });
      }
      const trailing = (7 - (cells.length % 7)) % 7;
      for (let d = 1; d <= trailing; d++) {
        const m = viewMonth === 12 ? 1 : viewMonth + 1;
        const y = viewMonth === 12 ? viewYear + 1 : viewYear;
        cells.push({ y, m, d, outside: true });
      }

      daysEl.innerHTML = '';
      cells.forEach(({ y, m, d, outside }) => {
        const iso = toIso(y, m, d);
        const btn = document.createElement('button');
        btn.type = 'button';
        btn.className = 'cal-day';
        if (outside) btn.classList.add('is-outside');
        if (iso === today) btn.classList.add('is-today');
        if (iso === selected) btn.classList.add('is-selected');
        btn.textContent = String(d);
        btn.setAttribute('aria-label', `${d} ${MONTHS[m - 1]} ${y}`);
        btn.addEventListener('click', () => {
          hidden.value = iso;
          viewYear = y;
          viewMonth = m;
          syncDisplay();
          close();
        });
        daysEl.appendChild(btn);
      });
    }

    function open() {
      instances.forEach((inst) => {
        if (inst.root !== root) inst.close();
      });
      const current = parseIso(hidden.value) || parseIso(todayIso());
      viewYear = current.y;
      viewMonth = current.m;
      renderGrid();
      popover.classList.remove('hidden');
      root.dataset.open = 'true';
      trigger.setAttribute('aria-expanded', 'true');
      positionPopover();
    }

    function close() {
      popover.classList.add('hidden');
      root.dataset.open = 'false';
      trigger.setAttribute('aria-expanded', 'false');
    }

    trigger.addEventListener('click', () => {
      if (root.dataset.open === 'true') close();
      else open();
    });

    trigger.addEventListener('keydown', (ev) => {
      if (ev.key === 'Escape' && root.dataset.open === 'true') {
        ev.preventDefault();
        close();
      } else if ((ev.key === 'ArrowDown' || ev.key === 'Enter' || ev.key === ' ') && root.dataset.open !== 'true') {
        ev.preventDefault();
        open();
      }
    });

    if (clearBtn) {
      clearBtn.addEventListener('click', (ev) => {
        ev.stopPropagation();
        hidden.value = '';
        syncDisplay();
        if (root.dataset.open === 'true') renderGrid();
      });
    }

    prevBtn.addEventListener('click', () => {
      if (viewMonth === 1) {
        viewMonth = 12;
        viewYear -= 1;
      } else {
        viewMonth -= 1;
      }
      renderGrid();
      positionPopover();
    });

    nextBtn.addEventListener('click', () => {
      if (viewMonth === 12) {
        viewMonth = 1;
        viewYear += 1;
      } else {
        viewMonth += 1;
      }
      renderGrid();
      positionPopover();
    });

    todayBtn.addEventListener('click', () => {
      const iso = todayIso();
      const t = parseIso(iso);
      hidden.value = iso;
      viewYear = t.y;
      viewMonth = t.m;
      syncDisplay();
      close();
    });

    if (actionCloseBtn) {
      actionCloseBtn.addEventListener('click', () => {
        if (!isRequired) {
          hidden.value = '';
          syncDisplay();
        }
        close();
      });
    }

    const parentForm = root.closest('form');
    if (parentForm) {
      parentForm.addEventListener('reset', () => {
        setTimeout(() => {
          hidden.value = defaultValue;
          syncDisplay();
          close();
        }, 0);
      });
      if (isRequired) {
        parentForm.addEventListener('submit', (ev) => {
          if (!hidden.value) {
            ev.preventDefault();
            open();
          }
        });
      }
    }

    syncDisplay();
    instances.push({ root, popover, positionPopover, close });
  });

  document.addEventListener('click', (ev) => {
    instances.forEach(({ root, popover, close }) => {
      if (!root.contains(ev.target) && !popover.contains(ev.target)) {
        close();
      }
    });
  });

  window.addEventListener('resize', () => {
    instances.forEach(({ positionPopover }) => positionPopover());
  });

  window.addEventListener('scroll', () => {
    instances.forEach(({ positionPopover }) => positionPopover());
  }, true);

  document.addEventListener('keydown', (ev) => {
    if (ev.key === 'Escape') {
      instances.forEach(({ close }) => close());
    }
  });
})();
