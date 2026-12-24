# i18n

Adding a language:

1. Copy `en.ts` to `<tag>.ts` (BCP 47, lowercase language + uppercase region: `de.ts`, `pt-BR.ts`).
   Translate every value; keep every key, named `{hole}` and plural key (a hole may move, not be
   renamed). Plural values are objects keyed by `Intl.PluralRules` category (`one`, `few`,
   `other`, ...): give the forms your language needs, always including `other`.
2. Add `'locale.name.<tag>'`, the language's own name, to `en.ts` and every other catalogue.
3. Import it in `index.ts` and add it to `BUILTIN`: that map is the whole registry, and its keys are
   matched against `navigator.language`.
4. The catalogue must have exactly English's keys, holes and plurals; the parity test in
   `catalogue.test.ts` fails on any difference (`t()`'s per-key runtime fallback is only a safety
   net).
5. Pick it under **Advanced > This tool > Language**, or run with the browser or desktop locale set
   to the tag. `resolveLocale()` tries `pt-BR`, then the
   likely script (`zh-TW` → `zh-Hant`), then `pt`, then `en`, so regional and plain-language
   catalogues can coexist.
6. `bun test src/i18n`: the parity, unused-key and used-key tests replace checking the dev console.
