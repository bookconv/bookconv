# WebP artwork through AZW3 and legacy MOBI

Two authored EPUBs check covers, inline artwork, SVG image references, CSS backgrounds, and a WebP image listed directly in the spine. Together they contain 17 measured placements per route. Both tools finished all four round trips. The prior PageMink build (`fc096fb`) also finished all four and preserved 0 of 17 WebP placements per route.

| EPUB round trip | PageMink linked | PageMink pixel exact | Calibre 9.20.0 linked | Calibre 9.20.0 pixel exact |
|---|---:|---:|---:|---:|
| Through AZW3 | 17/17 | 17/17 | 16/17 | 8/17 |
| Through legacy MOBI | 15/17 | 15/17 | 12/17 | 0/17 |

The two missing PageMink MOBI placements were stylesheet backgrounds. PageMink retained all three frames at each of the four animated placements per route, including frame delays, finite and infinite loop counts, and frame disposal. Calibre retained one frame at each animated placement. The audit also checks EXIF orientation, alpha, a lossy WebP sample, and the embedded ICC profile. Pillow 11.3.0 with libwebp 1.5.0 decoded the source images for comparison. [Per-placement results](results.csv)

EPUBCheck 5.4.0 reported zero errors and warnings for both fixture EPUBs and all four PageMink reimports. The 47 existing complex EPUBs produced **94/94** byte-identical Kindle exports compared with the prior build. This audit measures decoded images and resources in reimported EPUBs. Animation playback on Kindle devices remains unverified. [Corpus hashes](corpus.csv) · [Pinned corpus sources](../complex/manifest.csv)

## Reproduce locally

Set `pagemink` and `prior` to absolute paths to builds of the current code and `fc096fb`. Set `epubcheck_jar` to the EPUBCheck 5.4.0 JAR. Run from the repository root with Calibre and Pillow installed.

```sh
run_dir=target/proof-kindle-webp
audit=bench/kindle-webp/audit.py
python3 -B "$audit" fixtures "$run_dir"

for name in artwork spine; do
  source="$run_dir/$name.epub"
  java -jar "$epubcheck_jar" "$source"
  for format in azw3 mobi; do
    for tool in pagemink calibre baseline; do
      output="$run_dir/$tool/$format/$name"
      mkdir -p "$(dirname "$output")"
      case "$tool" in
        pagemink) converter="$pagemink" ;;
        baseline) converter="$prior" ;;
      esac
      if [ "$tool" = calibre ]; then
        ebook-convert "$source" "$output.$format" --no-inline-toc
        ebook-convert "$output.$format" "$output.epub" --epub-version 3 --flow-size 0
      else
        "$converter" convert "$source" "$output.$format"
        "$converter" convert "$output.$format" "$output.epub"
      fi
      if [ "$tool" = pagemink ]; then
        java -jar "$epubcheck_jar" "$output.epub"
      fi
    done
  done
done

python3 -B "$audit" report "$run_dir" > "$run_dir/results.csv"
python3 -B "$audit" regression "$pagemink" "$prior" corpus/complex/epub > "$run_dir/corpus.csv"
```
