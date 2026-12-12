use super::*;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) type Why = &'static str;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const BARRIER: i64 = 80;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const THREAD_ID: i64 = 93;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const THREAD_ID_IN_GROUP: i64 = 95;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const FLAT_THREAD_ID: i64 = 96;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const WAVE_IS_FIRST_LANE: i64 = 110;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const WAVE_LANE_INDEX: i64 = 111;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const WAVE_LANE_COUNT: i64 = 112;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const WAVE_ANY: i64 = 113;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const WAVE_ALL: i64 = 114;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const WAVE_ALL_EQUAL: i64 = 115;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const WAVE_BALLOT: i64 = 116;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const WAVE_READ_AT: i64 = 117;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const WAVE_READ_FIRST: i64 = 118;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const WAVE_ACTIVE_OP: i64 = 119;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const WAVE_ACTIVE_BIT: i64 = 120;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const WAVE_PREFIX_OP: i64 = 121;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const QUAD_READ_AT: i64 = 122;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const QUAD_OP: i64 = 123;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const WAVE_ALL_BIT_COUNT: i64 = 135;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const WAVE_PREFIX_BIT_COUNT: i64 = 136;

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const NOT_KNOWN: Why = "lane pairs: a wave or thread operation the pairing does not know";

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const IN_REGION: Why = "lane pairs: a wave operation inside a per-lane branch";

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const LEAVES: Why = "lane pairs: a lane leaving the program inside a per-lane branch";

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const ENTERED: Why = "lane pairs: a per-lane branch entered from elsewhere";

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const JOINED: Why = "lane pairs: a per-lane branch joining other paths";

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const LOOPS: Why = "lane pairs: a per-lane loop";

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const MEMORY: Why = "lane pairs: thread-group memory";

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const BALLOT_USE: Why = "lane pairs: a ballot read other than by its dwords";

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const REDUCTION: Why = "lane pairs: a wave reduction the pairing does not combine";

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) const MALFORMED: Why = "lane pairs: the paired module is not well formed";

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) fn idoms(succ: &[Vec<usize>], root: usize) -> Vec<usize> {
    let n = succ.len();
    let mut seen = vec![false; n];
    let mut post = Vec::new();
    let mut stack = vec![(root, 0usize)];
    seen[root] = true;
    while let Some(top) = stack.last_mut() {
        let (b, k) = *top;
        top.1 += 1;
        match succ[b].get(k) {
            Some(&s) if !seen[s] => {
                seen[s] = true;
                stack.push((s, 0));
            }
            Some(_) => {}
            None => {
                post.push(b);
                stack.pop();
            }
        }
    }
    post.reverse();
    let rpo = post;
    let mut order = vec![usize::MAX; n];
    for (i, &b) in rpo.iter().enumerate() {
        order[b] = i;
    }
    let mut preds = vec![Vec::new(); n];
    for &b in &rpo {
        for &s in &succ[b] {
            preds[s].push(b);
        }
    }
    let mut idom = vec![usize::MAX; n];
    idom[root] = root;
    let mut changed = true;
    while changed {
        changed = false;
        for &b in rpo.iter().skip(1) {
            let mut new = usize::MAX;
            for &p in &preds[b] {
                if idom[p] == usize::MAX {
                    continue;
                }
                new = if new == usize::MAX {
                    p
                } else {
                    let (mut x, mut y) = (p, new);
                    while x != y {
                        while order[x] > order[y] {
                            x = idom[x];
                        }
                        while order[y] > order[x] {
                            y = idom[y];
                        }
                    }
                    x
                };
            }
            if new != idom[b] {
                idom[b] = new;
                changed = true;
            }
        }
    }
    idom
}

pub(in crate::ShaderIr::Emit::Bitcode::Pairs) struct Pairing<'m> {
    pub(in crate::ShaderIr::Emit::Bitcode::Pairs) m: &'m mut Module,

    pub(in crate::ShaderIr::Emit::Bitcode::Pairs) func_writes: Vec<bool>,

    pub(in crate::ShaderIr::Emit::Bitcode::Pairs) var: Vec<bool>,

    pub(in crate::ShaderIr::Emit::Bitcode::Pairs) head: Vec<Option<usize>>,

    pub(in crate::ShaderIr::Emit::Bitcode::Pairs) join: FxMap<usize, usize>,

    pub(in crate::ShaderIr::Emit::Bitcode::Pairs) joins: Vec<bool>,

    pub(in crate::ShaderIr::Emit::Bitcode::Pairs) map: Vec<Option<[V; 2]>>,

    pub(in crate::ShaderIr::Emit::Bitcode::Pairs) ballots: FxMap<u32, [V; 2]>,

    pub(in crate::ShaderIr::Emit::Bitcode::Pairs) later: Vec<(u32, usize)>,

    pub(in crate::ShaderIr::Emit::Bitcode::Pairs) lane: [V; 2],
    pub(in crate::ShaderIr::Emit::Bitcode::Pairs) flat: [V; 2],
}
