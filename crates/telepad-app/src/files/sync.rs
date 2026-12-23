//! rsync, transfer settings, Synchronize.

use super::*;

/// rsync, transfer settings, Synchronize, Diff.
pub(super) fn sync(
    s: &mut FileSession,
    d: &mut FileDraft,
    host_entry: &dyn Fn(&str) -> Option<HostEntry>,
    fx: &mut Vec<FmEffect>,
    now: Instant,
    msg: FmMsg,
) {
    let id = s.id;
    match msg {
        FmMsg::RsyncChecked { result, .. } => s.rsync = Some(result),
        FmMsg::RsyncPreviewed {
            transfer, result, ..
        } => {
            if let Some(t) = s.transfer_mut(transfer) {
                t.state = match result {
                    Ok(list) => TState::Previewed(list),
                    Err(FileError::Cancelled) => TState::Cancelled,
                    Err(e) => TState::Failed(e.to_string()),
                };
            }
        }
        FmMsg::RsyncRun { transfer, .. } => {
            if let Some(t) = s.transfer_mut(transfer)
                && matches!(t.state, TState::Previewed(_))
            {
                t.state = TState::Running;
                t.started = Some(now);
                fx.push(FmEffect::Rsync {
                    id,
                    transfer,
                    direction: t.direction,
                    sources: t.sources.iter().map(|(p, _)| p.clone()).collect(),
                    dest: t.dest.clone(),
                    dry_run: false,
                    opts: t.opts.clone(),
                });
            }
        }
        FmMsg::OptionsLoaded { opts, .. } => s.opts = opts,
        FmMsg::OptionsOpen(_) => {
            d.opts_form = s.opts.clone();
            d.opts_exclude = s.opts.exclude.join("; ");
            d.show_opts = true;
        }
        FmMsg::OptionsSave(_) => {
            let opts = Options {
                exclude: Options::parse_exclude(&d.opts_exclude),
                ..d.opts_form.clone()
            };
            d.show_opts = false;
            if opts != s.opts {
                s.opts = opts.clone();
                fx.push(FmEffect::SaveOptions {
                    alias: s.host.alias.to_string(),
                    opts,
                });
            }
        }
        FmMsg::OptionsClose(_) => d.show_opts = false,
        FmMsg::SyncOpen(_) => {
            if s.status != Status::Ready {
                return;
            }
            if s.mode == Mode::Fallback {
                s.notice = Some("Synchronize needs SFTP on the host".into());
                return;
            }
            s.sync = Some(SyncView {
                left: s.local.path.clone(),
                right: s.remote.path.clone(),
                ..Default::default()
            });
        }
        FmMsg::SyncPreview(_) => {
            if let Some(v) = s.sync.as_mut()
                && !v.busy
            {
                v.busy = true;
                v.plan = None;
                v.planned = Some(d.sync);
                fx.push(FmEffect::SyncPlan {
                    id,
                    left: v.left.clone(),
                    right: v.right.clone(),
                    req: d.sync,
                    opts: s.opts.clone(),
                });
            }
        }
        FmMsg::SyncPlanned { result, .. } => {
            if let Some(v) = s.sync.as_mut() {
                v.busy = false;
                v.plan = Some(result);
            }
        }
        FmMsg::SyncRun(_) => {
            let ready = matches!(
                &s.sync,
                Some(SyncView {
                    busy: false,
                    plan: Some(Ok(_)),
                    planned: Some(_),
                    ..
                })
            );
            if !ready {
                return;
            }
            let Some(SyncView {
                left,
                right,
                plan: Some(Ok(plan)),
                planned: Some(_),
                ..
            }) = s.sync.take()
            else {
                return;
            };
            run_sync(s, plan, &left, &right, host_entry, fx, now);
        }
        FmMsg::SyncClose(_) => s.sync = None,
        FmMsg::Diff(_) => diff(s, d, fx),
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
