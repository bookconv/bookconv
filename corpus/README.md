# Project Gutenberg benchmark corpus

The [manifest](manifest.csv) pins the Project Gutenberg ID, title, contributors, language, rights label, source page, mirror URL, byte count, and SHA-256 for each EPUB.

Books are original Project Gutenberg EPUB downloads with the publisher's notices intact. Selection sampled text entries from the [offline catalog](https://www.gutenberg.org/ebooks/offline_catalogs.html) across eight languages. It used titles whose listed contributors had recorded death years through 1900. Each EPUB declares U.S. public-domain status in its package metadata, passes a ZIP integrity check, and has neither an EPUB encryption descriptor nor a DRM rights descriptor. The benchmark covers this collection's EPUBs. Project Gutenberg provides [rights and redistribution terms](https://www.gutenberg.org/policy/license.html) and explains how copyright status can vary by country.

## Restore the exact books

With GitHub CLI access to this repository, download the [corpus-v1 release snapshot](https://github.com/pagemink/PageMink/releases/tag/corpus-v1) and verify its contents.

```sh
gh release download corpus-v1 --pattern 'pagemink-corpus-v1.zip'
unzip -n pagemink-corpus-v1.zip -d corpus/books
python3 corpus/fetch.py --verify-only
```

You can also run `python3 corpus/fetch.py` to fetch missing EPUBs from the listed Project Gutenberg mirrors. Files are verified before they are installed. Gutenberg periodically regenerates EPUBs, so use the release snapshot if a mirror copy differs from the pinned checksum. See the [mirror download policy](https://www.gutenberg.org/policy/robot_access.html).
