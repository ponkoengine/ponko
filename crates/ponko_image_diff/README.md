# ponko_image_diff

CPU-only comparison of RGBA8 images, shared by the tools and the GPU
regression tests of [Ponko](https://ponko.dev/): a per-channel tolerance,
the share of pixels that differ, SSIM as structural evidence and a heat map
of where two images differ. No GPU and no window.

Games don't depend on it directly. The `ponko image-diff` command uses it
(<https://ponko.dev/guide/cli.html#ponko-image-diff>), and so does the
engine's MCP server for screenshot checks:

```sh
ponko image-diff before.png after.png --tolerance 2 --heatmap diff.png
```

In Rust: `compare(&a, &b, tolerance)`, `compare_files(a, b, tolerance,
output)` and `heatmap(&a, &b, tolerance)`; the API reference is on docs.rs.
