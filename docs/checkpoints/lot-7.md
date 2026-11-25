# Checkpoints du lot 7 (`collector-service`)

## SYNC-02 : seqlock inter-processus (`crates/fa-sync/src/seqlock.rs`)

Statut : compris.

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
- Test inter-processus de 10 s (écrivain et lecteur dans deux processus, zone partagée réelle) : 24,7 millions d'instantanés publiés, 3,2 millions lus, 0 déchiré.

Compris : 2026-11-24

## WIN-04 : mémoire partagée et pipe avec DACL (`crates/fa-win/src/{sec,shm,pipe}.rs`, `crates/fa-sync/src/layout.rs`)

Statut : compris.

**Ce que ça fait.** Le collecteur crée une zone de mémoire partagée nommée et un pipe nommé, tous deux protégés par un
descripteur de sécurité (DACL) construit depuis une chaîne SDDL. L'interface ouvre la mémoire en lecture seule et parle
au pipe. Rien ici n'ouvre un processus : seulement des objets noyau que nous créons nous-mêmes.

**Les blocs `unsafe`, un par un.**
1. `sec::SecurityDescriptor::from_sddl` : `ConvertStringSecurityDescriptorToSecurityDescriptorW` reçoit une chaîne UTF-16
   terminée par NUL qui vit pendant l'appel, et écrit un pointeur de descripteur alloué par le système. Libéré une seule
   fois par `LocalFree` dans `Drop`. Une SDDL mal formée renvoie une erreur (testé).
2. `sec::dacl_sddl` : `GetSecurityInfo` relit la DACL réelle d'un objet noyau, `ConvertSecurityDescriptor...` la remet en
   texte, on copie la tranche UTF-16 (longueur donnée par l'API) puis on libère les deux blocs. Sert aux tests et à la
   vérification d'installation : on compare ce que le système tient vraiment à ce que nous voulions.
3. `shm::SharedRegion::create` : `CreateFileMappingW` sur le fichier d'échange (pagefile), avec le descripteur. Si le nom
   existe déjà (`ERROR_ALREADY_EXISTS`), quelqu'un l'a créé avant nous : on ferme et on refuse (squatting). Le mapping
   est rempli de zéros par le système.
4. `shm::SharedRegion::open_read` et `map` : `OpenFileMappingW(FILE_MAP_READ)` puis `MapViewOfFile`. La vue du lecteur est
   en lecture seule : une écriture ferait planter le processus, et la DACL interdit même d'ouvrir en écriture
   (test : accès refusé). Une zone plus petite que demandé est refusée par le système.
5. `shm::SharedRegion::drop` : `UnmapViewOfFile` puis `CloseHandle`, chacun une fois.
6. `pipe::PipeServer::create` : `CreateNamedPipeW` avec `FILE_FLAG_FIRST_PIPE_INSTANCE` (échoue si le nom existe),
   `PIPE_REJECT_REMOTE_CLIENTS` (pas d'accès réseau), une seule instance, mode octets, E/S asynchrones (overlapped) pour
   pouvoir borner chaque attente.
7. `pipe::PipeServer::run` : lance une opération overlapped (`ConnectNamedPipe`, `ReadFile`, `WriteFile`) avec une
   structure `OVERLAPPED` locale et un évènement. Attente bornée (`WaitForSingleObject`) ; au dépassement, `CancelIoEx`
   puis `GetOverlappedResult(attendre = oui)`, pour que le tampon et la structure ne soient jamais libérés pendant que le
   noyau les utilise. C'est le point le plus délicat : l'invariant est « aucune opération ne survit à `run` ».
8. `pipe::disconnect`, `client_pid`, `drop` : appels simples sur nos propres handles. `client_pid` renvoie un entier pour
   le journal des rejets, jamais un handle, jamais utilisé pour agir.
9. `fa-sync::layout` : l'arithmétique de pointeur vers les trois slots (les décalages s'additionnent à `total_bytes()`,
   vérifié à l'ouverture) et les mots d'en-tête lus/écrits en atomique ; le magic est écrit en dernier avec `Release`.

**Pourquoi c'est correct.** Chaque handle a un propriétaire unique et une fermeture unique ; la DACL est protégée (`D:P`),
donc pas d'héritage ; les octets de la zone ne sont touchés que par des atomiques (SYNC-02) ; la longueur annoncée sur
le pipe est comparée à 64 Kio avant de lire le corps (un message de 100 Kio est refusé sans lire son corps, 64 Kio
passe ; tests).

**Ce qui le casse.** Une SDDL trop généreuse (accès écriture pour trop de monde) ; relire la zone côté collecteur ;
libérer le tampon d'une opération overlapped encore en cours ; un deuxième écrivain ; un handle vers un autre processus
(aucun appel `OpenProcess`, le test source de la tâche 3.4 le garantit pour ces modules).

**Comment c'est vérifié.** Tests : relecture de la DACL (3 entrées SY, BA, WD pour un test non élevé), ouverture en
écriture refusée, second création refusée, zone trop petite refusée, 64 Kio accepté / 100 Kio refusé, expiration d'un
client muet, en-tête (magic, version, taille) vérifié par le lecteur, Miri sur la disposition, test inter-processus de
10 s (voir SYNC-02). Mutant tué : seuil du pipe doublé (le test des 100 Kio échoue). Mutant survivant, assumé : retirer
`FILE_FLAG_FIRST_PIPE_INSTANCE` ne change rien tant que `nMaxInstances = 1` interdit déjà une seconde instance ; le
drapeau reste en défense en profondeur.

Compris : 2026-11-25

## WIN-04 (suite) : durcissement du collecteur et extrémités sûres de la mémoire (`fa-win/src/harden.rs`, `fa-sync/src/shared.rs`)

Statut : compris.

**`harden.rs`.** (1) `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)` : appel sans pointeur, il change la
politique de recherche de DLL de **ce** processus, qui ne charge plus que depuis System32 (menace T02 : pas de DLL
déposée dans un dossier modifiable). (2) `CreateMutexW` avec une SDDL SYSTEM + Administrateurs : le mutex
`Global\FrameAutopsy.Collector` sert d'instance unique ; si le nom existe déjà (`ERROR_ALREADY_EXISTS`) on ferme notre
handle et on renvoie « déjà lancé ». (3) `CloseHandle` dans `Drop`, une fois.

**`shared.rs`.** `Publisher::create` et `Subscriber::open` possèdent le mapping (`SharedRegion`) et le lecteur/écrivain
bruts : le pointeur ne survit jamais à la vue (le champ `_region` est déclaré après l'écrivain, et le `Drop` de
l'écrivain ne déréférence rien). Deux blocs `unsafe` : `ShmWriter::init` (zone neuve de `total_bytes()` octets remplie
de zéros, un seul écrivain car `create` refuse un nom existant) et `ShmReader::open` (zone lisible, en-tête validé).

**Ce qui les casse.** Un second écrivain ; un `Publisher` dont la région est libérée avant l'écrivain (impossible tant
que les champs restent dans cet ordre) ; appeler `restrict_dll_search` trop tard (après un chargement de DLL).

**Comment c'est vérifié.** Tests : le deuxième détenteur du mutex reçoit `None` tant que le premier vit ; le sous-
scripteur relit ce que le publieur écrit et un nom absent échoue ; Miri ne couvre pas ces tests (API Windows),
mais la disposition et le seqlock qu'ils utilisent le sont.

Compris : 2026-11-25

## WIN-04 (fin) : mesure de ses propres ressources (`crates/fa-win/src/selfstat.rs`)

Statut : en attente de « compris WIN-04c ».

Quatre blocs `unsafe`, tous sur le pseudo-handle du processus courant (jamais `OpenProcess`) : `GetCurrentProcess`
(aucun argument), `GetProcessTimes` (quatre `FILETIME` locaux valides en sortie : temps noyau + utilisateur), puis
`K32GetProcessMemoryInfo` avec une structure `PROCESS_MEMORY_COUNTERS_EX` : le pointeur est converti vers le début de la
structure, `PROCESS_MEMORY_COUNTERS`, comme la documentation le prévoit, et `cb` porte la taille de la structure
étendue (c'est ce qui donne `PrivateUsage`). Ce qui le casse : un `cb` plus petit que la structure réellement passée
(l'API écrirait ou refuserait selon la taille), un vrai handle d'un autre processus (interdit par le test source).
Vérifié par un test : le temps CPU monte après du calcul et les octets privés montent après une allocation de 64 Mio.

Compris : _en attente_
