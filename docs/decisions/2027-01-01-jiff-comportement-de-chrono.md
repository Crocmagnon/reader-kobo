# jiff à la place de chrono : garder le comportement de chrono

Date: 2027-01-01 · Status: accepted

## Context

chrono est abandonné (#320). jiff diffère sur deux points visibles : un `TZ` illisible le laisse en
UTC, là où chrono revient au fuseau de `/etc/localtime` ; certaines directives `strftime`, que
`Settings.toml` permet de saisir, s'écrivent autrement.

## Decision

`crates/core/src/clock.rs` garde le comportement de chrono : retour à `/etc/localtime`, et traduction
de `%Z`, `%c`, `%x`, `%r`, `%v`, `%+` et `%f`.

## Rejected options and why

- Laisser jiff faire : une heure fausse sans message, et des formats saisis qui changent de sens.

## Consequences

Restent différents, sans traduction : `%-f`, `%_f`, `%0f`, `%_s`, `%0s` ; `%C` avant l'an 1000 ;
`%.f`, qui n'a plus de zéros finaux ; le décalage d'avant 1911, avec ses secondes. Sans
`/etc/localtime`, `/etc/timezone` n'est plus lu. Un changement de fuseau est vu au bout de cinq
minutes au plus, au lieu d'une seconde.
