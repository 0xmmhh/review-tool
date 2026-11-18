//! Built-in sample diff for `--demo`.

/// Sample unified diff.
pub const DIFF: &str = "\
diff --git a/crates/fff-nvim/src/path_shortening.rs b/crates/fff-nvim/src/path_shortening.rs
--- a/crates/fff-nvim/src/path_shortening.rs
+++ b/crates/fff-nvim/src/path_shortening.rs
@@ -10,8 +10,8 @@ impl PathCache {
     fn new() -> Self {
-        let cache = Lazy::new(HashMap::new);
+        let cache = LazyLock::new(HashMap::new);
         Self { cache }
     }
 
     fn evict(&mut self, limit: usize) {
-        while self.cache.len() > limit { self.cache.pop(); }
+        self.cache.truncate(limit);
     }
@@ -40,6 +40,6 @@ fn truncate_line_for_ali
     let trimmed = line.trim_end();
-    let end = ceil_char_boundary(trimmed, max_len);
+    let end = trimmed.ceil_char_boundary(max_len);
     &trimmed[..end]
 }
 
diff --git a/crates/fff-nvim/src/output.rs b/crates/fff-nvim/src/output.rs
--- a/crates/fff-nvim/src/output.rs
+++ b/crates/fff-nvim/src/output.rs
@@ -5,4 +5,5 @@ mod tests {
 fn clip(s: &str, n: usize) -> &str {
-    &s[..floor_boundary(s, n)]
+    let n = s.floor_char_boundary(n);
+    &s[..n]
 }
";
