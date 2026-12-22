//! `stack`: the most native stack that the parser's entry points use, on
//! every input set and on fuzz corpora (decision D89).
//!
//! This is the command's search. Given `n` inputs and a way to run
//! batches of them on threads of a given size of stack, it finds the
//! smallest size on which every input runs, and an input that needs it:
//! it tries 1 KiB, 2 KiB, 4 KiB and so on, until every input runs, then
//! bisects down to [`STEP`] bytes. When some batch fails at a size, a
//! batch that runs there holds no input that needs the most, so only the
//! inputs of the failed batches go on to the next size, in smaller
//! batches. At the end, the input that needs the most is alone in its
//! batch, or follows the fewest inputs it needs before it.

/// The search's resolution, in bytes. glibc rounds a thread's stack size
/// down to a multiple of the alignment of its static TLS, at least 64
/// bytes on x86-64 (glibc 2.39's `nptl/allocatestack.c` L332 and
/// `sysdeps/x86/nptl/pthreaddef.h` L38): the smallest size on which each
/// of a dozen inputs ran alone, found to the byte, was a multiple of 64.
/// A finer step measures nothing more (decision D89).
pub const STEP: usize = 64;

/// The first size that the search tries, in bytes.
const START: usize = 1024;

/// The most stack that the search tries, in bytes. An input that needs
/// more recurses, which rule 5 forbids: the run fails.
const CEILING: usize = 64 * 1024 * 1024;

/// What the search found: the most stack that an input needs, in multiples
/// of [`STEP`] bytes, and an input that needs that much.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Deepest {
    bytes: usize,
    input: usize,
    /// How many inputs ran before it in its worker. An input's need can
    /// depend on them: the allocator's path, and so its stack, depends on
    /// the heap they leave (decision D89).
    after: usize,
}

/// The smallest size, a multiple of [`STEP`] no larger than `ceiling`, at
/// which every one of `n` inputs fits, and an input that needs it (module
/// docs). `fits(size, batches)` says for each batch of input
/// indices whether its inputs, run in order in one worker, fit in `size`;
/// a round makes at most `batches` batches. Sizes are tried from `start`
/// up, doubling, then halved down; `start` must be a multiple of
/// [`STEP`].
fn deepest<F>(
    n: usize,
    start: usize,
    ceiling: usize,
    batches: usize,
    mut fits: F,
) -> Result<Option<Deepest>, String>
where
    F: FnMut(usize, &[&[usize]]) -> Result<Vec<bool>, String>,
{
    if n == 0 {
        return Ok(None);
    }
    let mut candidates: Vec<usize> = (0..n).collect();
    // Every candidate fits at `hi`. Once a round has failed, the first batch
    // that failed in the last round to fail is `failed`, and its size `lo`.
    let mut lo = 0;
    let mut failed: Option<Vec<usize>> = None;
    let mut size = start;
    let mut hi = loop {
        let over = round(size, &candidates, batches, &mut fits)?;
        let Some(first) = over.first() else {
            break size;
        };
        if size >= ceiling {
            return Err(format!(
                "inputs need more than {ceiling} bytes of stack; input {} is one",
                first.first().copied().unwrap_or(0)
            ));
        }
        lo = size;
        failed = Some(first.clone());
        candidates = over.concat();
        size = size.saturating_mul(2).min(ceiling);
    };
    while hi - lo > STEP {
        let mid = lo + (hi - lo) / 2 / STEP * STEP;
        let over = round(mid, &candidates, batches, &mut fits)?;
        match over.first() {
            None => hi = mid,
            Some(first) => {
                lo = mid;
                failed = Some(first.clone());
                candidates = over.concat();
            }
        }
    }
    let batch = match failed {
        Some(batch) => batch,
        // No size below `hi` was seen to fail: try the one left.
        None => match round(lo, &candidates, batches, &mut fits)?.first() {
            Some(first) => first.clone(),
            None => {
                return Ok(Some(Deepest {
                    bytes: lo,
                    input: candidates.first().copied().unwrap_or(0),
                    after: 0,
                }));
            }
        },
    };
    let (input, after) = isolate(lo, batch, batches, &mut fits)?;
    Ok(Some(Deepest {
        bytes: hi,
        input,
        after,
    }))
}

/// An input of `batch`, which fails at `size`, that fails there in a batch
/// of its own, or else after the fewest inputs before it in `batch`: the
/// input and how many ran before it.
fn isolate<F>(
    size: usize,
    mut batch: Vec<usize>,
    batches: usize,
    fits: &mut F,
) -> Result<(usize, usize), String>
where
    F: FnMut(usize, &[&[usize]]) -> Result<Vec<bool>, String>,
{
    while batch.len() > 1 {
        if let Some(first) = round(size, &batch, batches.max(2), fits)?
            .into_iter()
            .next()
        {
            batch = first;
            continue;
        }
        // No part fails alone, so an input needs the heap that the ones
        // before it leave. A prefix that fails stays failing when it grows:
        // find the shortest.
        let (mut fit, mut fail) = (0, batch.len());
        while fail - fit > 1 {
            let mid = fit + (fail - fit) / 2;
            let prefix = batch.get(..mid).ok_or("no such prefix")?;
            if fits(size, &[prefix])?.first() == Some(&true) {
                fit = mid;
            } else {
                fail = mid;
            }
        }
        let input = *batch.get(fail - 1).ok_or("no such input")?;
        return Ok((input, fail - 1));
    }
    let input = *batch.first().ok_or("an empty batch failed")?;
    Ok((input, 0))
}

/// One round of the search: split the candidates into at most `batches`
/// batches, try them at `size`, and return the batches that do not fit.
fn round<F>(
    size: usize,
    candidates: &[usize],
    batches: usize,
    fits: &mut F,
) -> Result<Vec<Vec<usize>>, String>
where
    F: FnMut(usize, &[&[usize]]) -> Result<Vec<bool>, String>,
{
    let per = candidates.len().div_ceil(batches.max(1)).max(1);
    let chunks: Vec<&[usize]> = candidates.chunks(per).collect();
    let result = fits(size, &chunks)?;
    Ok(chunks
        .iter()
        .zip(result)
        .filter(|(_, fit)| !fit)
        .map(|(chunk, _)| chunk.to_vec())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A search over inputs that need `needs[i]` bytes, and `extra` more
    /// when one of the inputs `context` ran before them in their batch, as
    /// `fits` would see them; and the number of batches it ran.
    fn search_with(
        needs: &[usize],
        context: &[usize],
        extra: usize,
        batches: usize,
    ) -> (Option<Deepest>, usize) {
        let mut runs = 0;
        let found = deepest(needs.len(), START, CEILING, batches, |size, chunks| {
            runs += chunks.len();
            Ok(chunks
                .iter()
                .map(|chunk| {
                    chunk.iter().enumerate().all(|(k, &i)| {
                        let after = chunk.iter().take(k).any(|j| context.contains(j));
                        needs[i] + if after { extra } else { 0 } <= size
                    })
                })
                .collect())
        })
        .unwrap();
        (found, runs)
    }

    fn search(needs: &[usize], batches: usize) -> (Option<Deepest>, usize) {
        search_with(needs, &[], 0, batches)
    }

    fn found(bytes: usize, input: usize, after: usize) -> Option<Deepest> {
        Some(Deepest {
            bytes,
            input,
            after,
        })
    }

    #[test]
    fn the_search_finds_the_most_and_who_needs_it() {
        let mut needs = vec![3_000; 10_000];
        needs[1234] = 5_210;
        needs[777] = 5_100;
        let (result, runs) = search(&needs, 16);
        // 5,210 rounded up to a multiple of STEP.
        assert_eq!(result, found(5_248, 1234, 0));
        // Far fewer than a search per input would run.
        assert!(runs < 400, "{runs} batches");
    }

    #[test]
    fn the_search_starts_low_and_ends_on_a_step() {
        assert_eq!(search(&[0, 10], 4).0, found(STEP, 1, 0));
        assert_eq!(search(&[0, 0], 4).0, found(0, 0, 0));
        assert_eq!(search(&[], 4).0, None);
        assert_eq!(search(&[START * 8 + 1], 1).0, found(START * 8 + STEP, 0, 0));
    }

    #[test]
    fn an_input_that_needs_what_others_leave_is_found_after_them() {
        // An input needs 200 bytes more when input 7 ran before it in its
        // batch, as when a heap that input 7 left sends malloc down a
        // deeper path. Alone, every input needs 2,000 bytes.
        let needs = vec![2_000; 100];
        let (result, _) = search_with(&needs, &[7], 200, 4);
        let result = result.unwrap();
        // 2,200 rounded up to a multiple of STEP.
        assert_eq!(result.bytes, 2_240);
        // Every input after input 7 in its batch needs as much. The search
        // narrows the batch down to inputs 7 and 8, neither of which fails
        // alone, and reports input 8, after one other.
        assert_eq!((result.input, result.after), (8, 1));
    }

    #[test]
    fn an_input_past_the_ceiling_fails_the_search() {
        let result = deepest(2, START, 4 * START, 2, |size, chunks| {
            Ok(chunks
                .iter()
                .map(|c| c.iter().all(|&i| i == 0 || size > 1 << 40))
                .collect())
        });
        assert!(result.unwrap_err().contains("need more than 4096 bytes"));
    }
}
