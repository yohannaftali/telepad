//! The data grid: pages, filters, edits.

use super::*;

/// Pages and edits of the data grid.
pub(super) fn data(s: &mut DbSession, d: &mut DbDraft, fx: &mut Vec<DbEffect>, msg: DbMsg) {
    match msg {
        DbMsg::DataReload(_) => {
            if s.data.edits.is_empty() {
                reload_page(s, fx);
            } else {
                s.error = Some("Post or discard the changes first".into());
            }
        }
        DbMsg::DataApplyFilter(_) => {
            if !s.data.edits.is_empty() {
                s.error = Some("Post or discard the changes first".into());
                return;
            }
            s.data.filter = d.data_filter.trim().to_string();
            s.data.cols = d
                .col_filters
                .iter()
                .filter(|(_, v)| !v.trim().is_empty())
                .map(|(c, v)| (c.clone(), v.trim().to_string()))
                .collect();
            s.data.offset = 0;
            d.pager.reset();
            reload_page(s, fx);
        }
        DbMsg::DataSort { column, .. } => {
            if !s.data.edits.is_empty() {
                s.error = Some("Post or discard the changes first".into());
                return;
            }
            s.data.sort = match s.data.sort.take() {
                Some((c, false)) if c == column => Some((c, true)),
                Some((c, true)) if c == column => None,
                _ => Some((column, false)),
            };
            s.data.offset = 0;
            d.pager.reset();
            reload_page(s, fx);
        }
        DbMsg::DataPage { forward, .. } => {
            if !s.data.edits.is_empty() {
                s.error = Some("Post or discard the changes first".into());
                return;
            }
            let full = s
                .data
                .grid
                .as_ref()
                .is_some_and(|g| g.rows.len() as u64 >= s.data.limit);
            if forward && full {
                s.data.offset += s.data.limit;
            } else if !forward && s.data.offset > 0 {
                s.data.offset = s.data.offset.saturating_sub(s.data.limit);
            } else {
                return;
            }
            reload_page(s, fx);
        }
        DbMsg::DataLimit { limit, .. } => {
            if s.data.edits.is_empty() && limit > 0 {
                s.data.limit = limit;
                s.data.offset = 0;
                let mut p = crate::pager::Pager::new(limit as usize);
                p.continuous = d.pager.continuous;
                p.mode_set = d.pager.mode_set;
                d.pager = p;
                reload_page(s, fx);
            }
        }
        DbMsg::DataGo(_) => {
            if !s.data.edits.is_empty() {
                s.error = Some("Post or discard the changes first".into());
                d.pager = pager_of(&s.data, &d.pager);
                return;
            }
            let per = d.pager.per_page.max(1) as u64;
            let offset = d.pager.page as u64 * per;
            // Rows added in continuous mode (#152) go when the mode or the
            // size changes: the grid starts again from its first page.
            let grown = s
                .data
                .grid
                .as_ref()
                .is_some_and(|g| g.rows.len() as u64 > per);
            if per != s.data.limit || offset != s.data.offset || grown {
                s.data.limit = per;
                s.data.offset = offset;
                reload_page(s, fx);
            }
        }
        DbMsg::DataMore(_) => {
            let Some(g) = &s.data.grid else {
                return;
            };
            let next = s.data.offset + g.rows.len() as u64;
            let done = s.data.exhausted || s.data.total.is_some_and(|t| next >= t);
            if s.data.loading || s.data.appending.is_some() || done {
                return;
            }
            if let Some(DbJob::Page {
                table,
                filter,
                cols,
                sort,
                limit,
                ..
            }) = page_job(s)
            {
                s.data.appending = Some(next);
                job(
                    fx,
                    s.id,
                    DbJob::Page {
                        table,
                        filter,
                        cols,
                        sort,
                        offset: next,
                        limit,
                    },
                );
            }
        }
        DbMsg::SetHidden { hidden, .. } => {
            if let Some(t) = &s.data.table
                && hidden != s.data.hidden
            {
                s.data.hidden = hidden.clone();
                fx.push(DbEffect::SaveHidden {
                    key: hidden_key(&s.target, t),
                    hidden,
                });
            }
        }
        DbMsg::HiddenLoaded { table, hidden, .. } => {
            if s.data.table.as_ref() == Some(&table) {
                s.data.hidden = hidden;
            }
        }
        DbMsg::PageLoaded {
            table,
            offset,
            result,
            total,
            ..
        } => {
            if s.data.table.as_ref() != Some(&table) {
                return;
            }
            if s.data.appending == Some(offset) {
                // Continuous mode (#152): the rows go after the ones shown;
                // edits keep their row numbers.
                s.data.appending = None;
                match result {
                    Ok(more) => {
                        s.data.exhausted = (more.rows.len() as u64) < s.data.limit;
                        if total.is_some() {
                            s.data.total = total;
                        }
                        match &mut s.data.grid {
                            Some(g) if g.columns == more.columns => g.rows.extend(more.rows),
                            _ => s.data.exhausted = true,
                        }
                        d.pager.loaded = s.data.grid.as_ref().map_or(0, |g| g.rows.len());
                    }
                    Err(e) => s.data.error = Some(e),
                }
            } else if s.data.offset == offset && s.data.appending.is_none() {
                s.data.loading = false;
                s.data.total = total;
                match result {
                    Ok(g) => {
                        s.data.exhausted = (g.rows.len() as u64) < s.data.limit;
                        d.pager.loaded = g.rows.len();
                        s.data.grid = Some(g);
                        s.data.error = None;
                    }
                    Err(e) => s.data.error = Some(e),
                }
            }
        }
        DbMsg::SetCell {
            row, col, value, ..
        } => {
            if s.edit_blocked().is_some() || !s.column_editable(col) {
                return;
            }
            match row {
                RowRef::Existing(r) => {
                    let original = s
                        .data
                        .grid
                        .as_ref()
                        .and_then(|g| g.rows.get(r))
                        .and_then(|row| row.get(col))
                        .cloned();
                    match original {
                        Some(o) if o.editable() && o.as_value() == value.as_deref() => {
                            s.data.edits.changed.remove(&(r, col));
                        }
                        Some(_) => {
                            s.data.edits.changed.insert((r, col), value);
                        }
                        None => {}
                    }
                }
                RowRef::New(i) => {
                    if let Some(cell) = s
                        .data
                        .edits
                        .inserted
                        .get_mut(i)
                        .and_then(|r| r.get_mut(col))
                    {
                        *cell = Some(value);
                    }
                }
            }
        }
        DbMsg::InsertRow(_) => {
            if s.edit_blocked().is_none()
                && let Some(g) = &s.data.grid
            {
                s.data.edits.inserted.push(vec![None; g.columns.len()]);
                d.selected_row = Some(RowRef::New(s.data.edits.inserted.len() - 1));
            }
        }
        DbMsg::DeleteRow { row, .. } => {
            if s.edit_blocked().is_some() {
                return;
            }
            match row {
                RowRef::Existing(r) => {
                    if !s.data.edits.deleted.remove(&r) {
                        s.data.edits.deleted.insert(r);
                    }
                }
                RowRef::New(i) => {
                    if i < s.data.edits.inserted.len() {
                        s.data.edits.inserted.remove(i);
                        d.selected_row = None;
                    }
                }
            }
        }
        DbMsg::Discard(_) => {
            s.data.edits = Edits::default();
            d.cell = None;
            s.error = None;
        }
        DbMsg::Post(_) => match post_statements(s) {
            Ok(v) if v.is_empty() => s.notice = Some("Nothing to post".into()),
            Ok(statements) => {
                s.error = None;
                s.confirm = Some(DbConfirm::Post { statements });
            }
            Err(e) => s.error = Some(e),
        },
        DbMsg::Posted { result, .. } => {
            s.data.loading = false;
            if let Some(run) = s.running_log.take() {
                let (outcome, rows, error) = match &result {
                    Ok(n) => (Outcome::Done, Some(*n), String::new()),
                    Err(e) => (Outcome::RolledBack, None, e.clone()),
                };
                log_sql(s, d, fx, &run, outcome, rows, error, None);
            }
            match result {
                Ok(n) => {
                    s.data.edits = Edits::default();
                    d.cell = None;
                    s.notice = Some(format!("Saved: {n} row(s) changed"));
                    reload_page(s, fx);
                }
                Err(e) => s.error = Some(e),
            }
        }
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
