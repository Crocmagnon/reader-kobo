# jiff à la place de chrono : garder le repli du fuseau, pas le sens des directives

Date: 2027-01-01 · Status: accepted

## Context

chrono est abandonné (#320). jiff diffère sur deux points visibles : un `TZ` illisible le laisse en
UTC, là où chrono revient au fuseau de `/etc/localtime` ; certaines directives `strftime`, que
`Settings.toml` permet de saisir, s'écrivent autrement.

## Decision

`crates/core/src/clock.rs` garde le retour à `/etc/localtime`. Les directives ont le sens que leur
donne jiff, dont la documentation est citée dans `contrib/Settings-sample.toml`.

## Rejected options and why

- Laisser jiff en UTC quand `TZ` est illisible : une heure fausse sans message.
- Traduire `%Z`, `%c`, `%x`, `%r`, `%v`, `%+` et `%f` pour garder le texte de chrono : écrit puis
  retiré. Les formats par défaut ne s'en servent pas, la traduction de `%+` n'était pas exacte, et la
  documentation citée devenait fausse.

## Consequences

Ces sept directives, ainsi que `%-f`, `%_f`, `%0f`, `%_s`, `%0s`, `%.f` et `%C` avant l'an 1000,
peuvent donner un autre texte dans un format saisi à la main. Le décalage d'avant 1911 s'écrit avec ses
secondes. Sans `/etc/localtime`, `/etc/timezone` n'est plus lu. Un changement de fuseau est vu au bout
de cinq minutes au plus, au lieu d'une seconde.
