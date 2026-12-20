use std::collections::{HashMap, HashSet};

use chrono::NaiveDate;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::budget::vocab::{CategoryKind, CategorySource, SystemKey};
use crate::db::UserWriteTx;
use crate::error::CoreError;
use crate::pg_decimal::PgDecimal;

const WINDOW_DAYS: i64 = 5;

#[derive(Clone, Copy)]
struct Candidate {
    id: Uuid,
    account_id: Uuid,
    day: NaiveDate,
    amount: Decimal,
}

fn interchangeable(a: &Candidate, b: &Candidate) -> bool {
    a.account_id == b.account_id
}

pub async fn pair_internal_transfers(tx: &mut UserWriteTx<'_>) -> Result<usize, CoreError> {
    let user_id = tx.user_id();
    let rows = sqlx::query!(
        r#"
        select t.id          as "id!",
               t.account_id  as "account_id!",
               t.spent_on    as "day!",
               t.amount      as "amount!: PgDecimal",
               a.currency    as "currency!",
               t.transfer_pair_id
        from transaction t
        join account a    on a.id = t.account_id
        join connection c on c.id = a.connection_id
        left join budget_category bc on bc.id = t.budget_category_id
        where c.user_id = $1
          and not budget_investment_leg(t.type)
          and t.amount <> 0
          and (
              (t.type = 'transfer'
               and not budget_user_chose(t.category_source, t.category_reviewed_at))
              or bc.kind = $2
          )
        order by t.spent_on
        "#,
        user_id,
        CategoryKind::Neutral as CategoryKind,
    )
    .fetch_all(&mut **tx)
    .await?;

    let mut current: HashMap<Uuid, Option<Uuid>> = HashMap::with_capacity(rows.len());
    let mut cur_ids: HashMap<String, u16> = HashMap::with_capacity(8);
    let mut grouped: HashMap<(u16, Decimal), Vec<Candidate>> = HashMap::new();

    for r in rows {
        current.insert(r.id, r.transfer_pair_id);
        let cur_id = if let Some(&cid) = cur_ids.get(&r.currency) {
            cid
        } else {
            let cid = cur_ids.len() as u16;
            cur_ids.insert(r.currency, cid);
            cid
        };
        let amt = r.amount.0;
        grouped
            .entry((cur_id, amt.abs()))
            .or_default()
            .push(Candidate {
                id: r.id,
                account_id: r.account_id,
                day: r.day,
                amount: amt,
            });
    }

    let mut pairs: Vec<(Uuid, Uuid)> = Vec::new();
    for mut group in grouped.into_values() {
        let has_out = group.iter().any(|c| c.amount < Decimal::ZERO);
        let has_in = group.iter().any(|c| c.amount > Decimal::ZERO);
        if !has_out || !has_in {
            continue;
        }
        loop {
            let mut round = nearest_pairs_in_group(&group);
            if round.is_empty() {
                round = forced_pairs_in_group(&group);
            }
            if round.is_empty() {
                break;
            }
            let taken: HashSet<Uuid> = round.iter().flat_map(|&(o, i)| [o, i]).collect();
            group.retain(|c| !taken.contains(&c.id));
            pairs.extend(round);
        }
    }

    let links: Vec<(Uuid, Uuid)> = pairs.iter().flat_map(|&(o, i)| [(o, i), (i, o)]).collect();
    let kept: Vec<Uuid> = links.iter().map(|&(id, _)| id).collect();

    sqlx::query!(
        r#"
        update transaction t
           set transfer_pair_id = null,
               budget_category_id = case when t.category_source = $3
                                         then null else t.budget_category_id end,
               category_source = case when t.category_source = $3
                                      then null else t.category_source end
         where t.account_id in (
                   select a.id from account a
                   join connection c on c.id = a.connection_id
                   where c.user_id = $1
               )
           and t.transfer_pair_id is not null
           and not (t.id = any($2))
        "#,
        user_id,
        &kept,
        CategorySource::Pair as CategorySource,
    )
    .execute(&mut **tx)
    .await?;

    let (ids, partners): (Vec<Uuid>, Vec<Uuid>) = links
        .into_iter()
        .filter(|(id, partner)| current.get(id).copied().flatten() != Some(*partner))
        .unzip();
    if ids.is_empty() {
        return Ok(0);
    }
    sqlx::query!(
        r#"
        update transaction t
           set transfer_pair_id = p.partner,
               budget_category_id = case when o.user_chose then t.budget_category_id else c.id end,
               category_source = case when o.user_chose then t.category_source else $4 end,
               category_confidence = case when o.user_chose then t.category_confidence end,
               category_reviewed_at = case when o.user_chose then t.category_reviewed_at end
          from unnest($1::uuid[], $2::uuid[]) as p(id, partner)
          join lateral (
              select budget_user_chose(x.category_source, x.category_reviewed_at) as user_chose
              from transaction x
              where x.id = p.id
          ) o on true,
               budget_category c
         where t.id = p.id
           and c.user_id = $3
           and c.system_key = $5
        "#,
        &ids,
        &partners,
        user_id,
        CategorySource::Pair as CategorySource,
        SystemKey::InternalTransfer as SystemKey,
    )
    .execute(&mut **tx)
    .await?;

    Ok(ids.len() / 2)
}

fn nearest_pairs_in_group(group: &[Candidate]) -> Vec<(Uuid, Uuid)> {
    let outs: Vec<&Candidate> = group.iter().filter(|c| c.amount < Decimal::ZERO).collect();
    let ins: Vec<&Candidate> = group.iter().filter(|c| c.amount > Decimal::ZERO).collect();
    if outs.is_empty() || ins.is_empty() {
        return Vec::new();
    }

    let nearest = |from: &Candidate, own: &[&Candidate], others: &[&Candidate]| -> Option<Uuid> {
        let mut best: Option<(i64, &Candidate)> = None;
        let mut tied = false;
        let mut tie_size = 0usize;
        let lo_day = from.day - chrono::Duration::days(WINDOW_DAYS);
        let hi_day = from.day + chrono::Duration::days(WINDOW_DAYS);
        let start = others.partition_point(|o| o.day < lo_day);
        for other in &others[start..] {
            if other.day > hi_day {
                break;
            }
            if other.account_id == from.account_id {
                continue;
            }
            let gap = (other.day - from.day).num_days().abs();
            match best {
                None => {
                    best = Some((gap, other));
                    tie_size = 1;
                }
                Some((best_gap, _)) if gap < best_gap => {
                    best = Some((gap, other));
                    tied = false;
                    tie_size = 1;
                }
                Some((best_gap, current)) if gap == best_gap => {
                    if !interchangeable(current, other) {
                        tied = true;
                    } else {
                        tie_size += 1;
                        if other.id < current.id {
                            best = Some((gap, other));
                        }
                    }
                }
                _ => {}
            }
        }
        if tied {
            return None;
        }
        if tie_size > 1 {
            let near = best.map(|(_, c)| c.day).unwrap_or(from.day);
            let near_lo = near - chrono::Duration::days(WINDOW_DAYS);
            let near_hi = near + chrono::Duration::days(WINDOW_DAYS);
            let own_start = own.partition_point(|c| c.day < near_lo);
            let mut twins = 0usize;
            for c in &own[own_start..] {
                if c.day > near_hi {
                    break;
                }
                if interchangeable(from, c) {
                    twins += 1;
                }
            }
            if twins != tie_size {
                return None;
            }
        }
        best.map(|(_, c)| c.id)
    };

    let out_choice: HashMap<Uuid, Uuid> = outs
        .iter()
        .filter_map(|o| nearest(o, &outs, &ins).map(|pick| (o.id, pick)))
        .collect();
    let in_choice: HashMap<Uuid, Uuid> = ins
        .iter()
        .filter_map(|i| nearest(i, &ins, &outs).map(|pick| (i.id, pick)))
        .collect();

    let mut pairs: Vec<(Uuid, Uuid)> = Vec::new();
    for (out_id, in_id) in out_choice {
        if in_choice.get(&in_id) == Some(&out_id) {
            pairs.push((out_id, in_id));
        }
    }
    pairs
}

fn forced_pairs_in_group(group: &[Candidate]) -> Vec<(Uuid, Uuid)> {
    let mut outs: Vec<Vec<&Candidate>> = Vec::new();
    let mut ins: Vec<Vec<&Candidate>> = Vec::new();
    let mut by_key: HashMap<(bool, Uuid, NaiveDate), usize> = HashMap::new();
    for c in group {
        let side = if c.amount < Decimal::ZERO {
            &mut outs
        } else {
            &mut ins
        };
        let slot = *by_key
            .entry((c.amount < Decimal::ZERO, c.account_id, c.day))
            .or_insert_with(|| {
                side.push(Vec::new());
                side.len() - 1
            });
        side[slot].push(c);
    }
    if outs.is_empty() || ins.is_empty() {
        return Vec::new();
    }
    for node in outs.iter_mut().chain(ins.iter_mut()) {
        node.sort_by_key(|c| c.id);
    }

    for reach in 0..=WINDOW_DAYS {
        let found = forced_in_group(&outs, &ins, reach);
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

fn forced_in_group(
    outs: &[Vec<&Candidate>],
    ins: &[Vec<&Candidate>],
    reach: i64,
) -> Vec<(Uuid, Uuid)> {
    let links: Vec<(usize, usize)> = (0..outs.len())
        .flat_map(|o| (0..ins.len()).map(move |i| (o, i)))
        .filter(|&(o, i)| {
            let (a, b) = (outs[o][0], ins[i][0]);
            a.account_id != b.account_id && (a.day - b.day).num_days().abs() <= reach
        })
        .collect();

    let n = outs.len();
    let mut parent: Vec<usize> = (0..n + ins.len()).collect();
    fn root(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    for &(o, i) in &links {
        let (a, b) = (root(&mut parent, o), root(&mut parent, n + i));
        parent[a] = b;
    }
    let mut clusters: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
    for &(o, i) in &links {
        clusters
            .entry(root(&mut parent, o))
            .or_default()
            .push((o, i));
    }

    let mut pairs = Vec::new();
    for cluster_links in clusters.into_values() {
        let mut out_nodes: Vec<usize> = cluster_links.iter().map(|l| l.0).collect();
        let mut in_nodes: Vec<usize> = cluster_links.iter().map(|l| l.1).collect();
        out_nodes.sort_unstable();
        out_nodes.dedup();
        in_nodes.sort_unstable();
        in_nodes.dedup();
        let out_rows: usize = out_nodes.iter().map(|&o| outs[o].len()).sum();
        let in_rows: usize = in_nodes.iter().map(|&i| ins[i].len()).sum();

        let full = max_pairing(outs, ins, &cluster_links, None);
        if full != out_rows || full != in_rows {
            continue;
        }

        let mut taken_out = vec![0usize; outs.len()];
        let mut taken_in = vec![0usize; ins.len()];
        for (skip, &(o, i)) in cluster_links.iter().enumerate() {
            let forced = full - max_pairing(outs, ins, &cluster_links, Some(skip));
            for _ in 0..forced {
                pairs.push((outs[o][taken_out[o]].id, ins[i][taken_in[i]].id));
                taken_out[o] += 1;
                taken_in[i] += 1;
            }
        }
    }
    pairs
}

fn max_pairing(
    outs: &[Vec<&Candidate>],
    ins: &[Vec<&Candidate>],
    links: &[(usize, usize)],
    skip: Option<usize>,
) -> usize {
    let mut out_left: Vec<usize> = outs.iter().map(Vec::len).collect();
    let mut in_left: Vec<usize> = ins.iter().map(Vec::len).collect();
    let mut flow = vec![0usize; links.len()];
    let mut total = 0;

    loop {
        let mut out_from: Vec<Option<usize>> = vec![None; outs.len()];
        let mut in_from: Vec<Option<usize>> = vec![None; ins.len()];
        let mut out_seen: Vec<bool> = out_left.iter().map(|&l| l > 0).collect();
        let mut queue: Vec<usize> = (0..outs.len()).filter(|&o| out_seen[o]).collect();
        let mut end = None;
        let mut head = 0;
        while head < queue.len() && end.is_none() {
            let o = queue[head];
            head += 1;
            for (k, &(lo, li)) in links.iter().enumerate() {
                if Some(k) == skip || lo != o || in_from[li].is_some() {
                    continue;
                }
                in_from[li] = Some(k);
                if in_left[li] > 0 {
                    end = Some(li);
                    break;
                }
                for (k2, &(lo2, li2)) in links.iter().enumerate() {
                    if li2 == li && flow[k2] > 0 && !out_seen[lo2] {
                        out_seen[lo2] = true;
                        out_from[lo2] = Some(k2);
                        queue.push(lo2);
                    }
                }
            }
        }
        let Some(mut i) = end else {
            return total;
        };
        in_left[i] -= 1;
        loop {
            let k = in_from[i].expect("reached in node has a link");
            flow[k] += 1;
            let o = links[k].0;
            match out_from[o] {
                None => {
                    out_left[o] -= 1;
                    break;
                }
                Some(back) => {
                    flow[back] -= 1;
                    i = links[back].1;
                }
            }
        }
        total += 1;
    }
}
