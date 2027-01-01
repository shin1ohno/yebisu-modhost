//! How a text file changes, for the person to read before it does.

/// Lines around a change that stay and are shown.
const AROUND: usize = 2;
/// Longer changes are shown as all old lines and then all new ones.
const MOST_COMPARED: usize = 1500;

/// Lines with `-` go, lines with `+` come, lines with a space stay.
pub fn difference(old: &str, new: &str) -> String {
    let is_same = old == new;
    let (old, new): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let pairs = old.iter().zip(&new);
    let start = pairs.take_while(|(a, b)| a == b).count();
    let rest = old.len().min(new.len()) - start;
    let pairs = old.iter().rev().zip(new.iter().rev()).take(rest);
    let end = pairs.take_while(|(a, b)| a == b).count();
    let (gone, come) = (&old[start..old.len() - end], &new[start..new.len() - end]);
    if gone.is_empty() && come.is_empty() {
        return match is_same {
            true => String::new(),
            false => " (only the ends of lines change)".to_owned(),
        };
    }
    let mut out = Vec::new();
    let before = &old[start.saturating_sub(AROUND)..start];
    out.extend(before.iter().map(|line| format!(" {line}")));
    if gone.len().max(come.len()) > MOST_COMPARED {
        out.extend(gone.iter().map(|line| format!("-{line}")));
        out.extend(come.iter().map(|line| format!("+{line}")));
    } else {
        compared(gone, come, &mut out);
    }
    let after = old.len() - end;
    let after = &old[after..(after + AROUND).min(old.len())];
    out.extend(after.iter().map(|line| format!(" {line}")));
    out.join("\n")
}

/// By the longest lines that both have in the same order.
fn compared(old: &[&str], new: &[&str], out: &mut Vec<String>) {
    let width = new.len() + 1;
    let mut common = vec![0_u16; (old.len() + 1) * width];
    for (i, a) in old.iter().enumerate().rev() {
        for (j, b) in new.iter().enumerate().rev() {
            common[i * width + j] = if a == b {
                common[(i + 1) * width + j + 1] + 1
            } else {
                common[(i + 1) * width + j].max(common[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < old.len() || j < new.len() {
        let is_same = i < old.len() && j < new.len() && old[i] == new[j];
        if is_same {
            out.push(format!(" {}", old[i]));
            (i, j) = (i + 1, j + 1);
        } else if j >= new.len()
            || i < old.len() && common[(i + 1) * width + j] >= common[i * width + j + 1]
        {
            out.push(format!("-{}", old[i]));
            i += 1;
        } else {
            out.push(format!("+{}", new[j]));
            j += 1;
        }
    }
}

#[cfg(test)]
#[path = "difference_tests.rs"]
mod tests;
