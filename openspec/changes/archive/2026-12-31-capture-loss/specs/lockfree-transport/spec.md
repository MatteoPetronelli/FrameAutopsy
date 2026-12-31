## MODIFIED Requirements

### Requirement: SPSC ring
`fa-sync` SHALL provide a single-producer single-consumer ring: power-of-two capacity, `T: Copy`, cache-line-padded
head and tail, Acquire/Release ordering, `MaybeUninit<T>` slots. `push` SHALL never block: when full it returns an error
and increments a drop counter. Waiting is the choice of the caller (`etw-capture`, bounded wait on a full ring).

#### Scenario: Consumer stalls
- **WHEN** the consumer stops reading and the ring fills
- **THEN** `push` returns at once with an error and the ring's counter of refused values grows
