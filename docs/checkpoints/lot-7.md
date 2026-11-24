# Checkpoints du lot 7 (`collector-service`)

## SYNC-02 : seqlock inter-processus (`crates/fa-sync/src/seqlock.rs`)

Statut : en attente de « compris SYNC-02 ».

**Ce que ça fait.** Une zone de mémoire partagée contient un compteur (mot 0) et une charge utile (mots 1 à N). Le
collecteur (un seul écrivain) y publie un instantané ; l'interface (n'importe quel nombre de lecteurs) le relit sans
verrou. Si un lecteur voit un instantané à moitié écrit, il recommence.

**Le protocole, avec chaque ordre mémoire.**
1. Écrivain : le compteur devient impair (« écriture en cours »), en `Relaxed` (seul l'écrivain l'écrit, il relit sa
   propre valeur).
2. Écrivain : `fence(Release)` (repère `WRITE-FENCE`). Elle garantit qu'aucun mot de la charge utile ne peut être vu
   avant que le compteur impair le soit. Sans elle, un lecteur pourrait lire un mot neuf avec un compteur encore pair.
3. Écrivain : les mots sont écrits un par un, en `Relaxed` atomique (pas de `volatile`, pas de `&T`).
4. Écrivain : le compteur devient pair par un `store(Release)` (repère `WRITE-PUBLISH`). Tous les mots écrits avant sont
   visibles avant ce compteur pair.
5. Lecteur : charge le compteur en `Acquire` (repère `READ-ACQUIRE`), qui s'apparie avec l'étape 4 : s'il voit le pair,
   il voit toute la charge utile correspondante. Impair : une écriture est en cours, il réessaie.
6. Lecteur : lit les mots en `Relaxed` atomique.
7. Lecteur : `fence(Acquire)` (repère `READ-FENCE`), puis relit le compteur. La fence empêche la relecture du compteur de
   « remonter » avant les lectures des mots. Compteur identique : aucune écriture n'a chevauché, l'instantané est
   cohérent. Différent : on recommence.

**Pourquoi c'est correct.** Tous les accès partagés sont atomiques (`AtomicU64::from_ptr`), donc il n'y a jamais de
course de données au sens du langage ; un instantané déchiré est détecté par le compteur, jamais renvoyé. Les
pointeurs bruts viennent de la projection du mapping ; aucune référence `&[u8]` ou `&T` n'est formée dans la zone.

**Ce qui le casse.** Affaiblir un des quatre repères ci-dessus (voir les mutants) ; remplacer un accès atomique par un
accès simple (course de données, comportement indéfini) ; deux écrivains ; une zone mal alignée ou trop petite ;
oublier de borner les tentatives (si l'écrivain meurt en plein écriture, le compteur reste impair : le lecteur borne
ses essais et renvoie `Stale`, menace T10 du modèle).

**Comment c'est vérifié.**
- Tests de protocole et test à deux threads (300 000 instantanés dont chaque mot dérive du même numéro) : 0 instantané
  déchiré.
- Miri (`cargo +nightly miri test -p fa-sync --test seqlock`) : aucun UB ni course de données.
- Mutants, sous Miri avec 24 graines chacun (x86 est fortement ordonné, donc la machine seule ne prouve rien) :
  fence d'écriture retirée, publication `Release` -> `Relaxed`, lecture `Acquire` -> `Relaxed`, fence de lecture
  retirée, seconde lecture du compteur ignorée, écriture simple au lieu d'atomique : **6 mutants sur 6 tués**.
- À venir : test inter-processus de 10 s avec sommes de contrôle (groupe 3, une fois la mémoire partagée en place).

Compris : _en attente_
