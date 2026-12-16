# KFX import feasibility

**Recommendation** — start with metadata inspection of a single, unencrypted KFX container. Keep KFX outside the conversion matrix until the reader can prove that it has all required content. AZW4 remains a separate unsupported input.

## Why the Kindle reader cannot simply accept another extension

Bookconv’s [Kindle reader](../src/mobi/mod.rs) checks Palm database signatures and reads PalmDOC or MOBI records. KFX has a different container model. The [KFX Input maintainer’s guide](https://www.mobileread.com/forums/showthread.php?t=291290) describes both monolithic books and deliveries split across a main file, metadata, optional resources and a voucher. A single file from a device can therefore be incomplete. The [KFX format notes](https://wiki.mobileread.com/wiki/KFX) are community documentation and need to be checked against fixtures.

## Proposed evaluation

1. Collect author-owned, redistributable, DRM-free fixtures with known title, language, author, section order and resource hashes. Include a simple novel, an illustrated book and a fixed-layout sample. Record the tool version and provenance of each fixture.
2. Add a bounded container reader with distinct errors for encryption, incomplete sets, missing resources and unsupported versions. Only read files explicitly selected by the caller. Reject encrypted content. No key handling or DRM removal.
3. Verify that the reader can resolve metadata and ordered sections before exposing it through `info`. Check truncated inputs, invalid references, cycles and oversize entries.
4. Map supported reflowable sections into Bookconv’s existing `Publication` model. Compare chapter order, normalized paragraphs, links and artwork against the original manuscripts, then run EPUBCheck. Reject unsupported layout modes instead of dropping pages.
5. Revisit multi-file input and fixed layout only after the single-container fixtures pass. Keep output disabled until a separate writing and validation workflow exists.

No KFX fixture was converted in this investigation. The next decision depends on obtaining representative unencrypted samples with redistribution permission.
