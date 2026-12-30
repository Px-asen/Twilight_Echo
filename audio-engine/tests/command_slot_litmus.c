// Reduced C11 model of AudioPipeline's three single-writer command slots.
// GenMC 0.20: genmc --rc11 command_slot_litmus.c
// Negative control (reader fence only): genmc --rc11 -- -DOMIT_RELEASE command_slot_litmus.c
#include <assert.h>
#include <pthread.h>
#include <stdatomic.h>

// Start with a valid publication. The graph ID stands in for its pointer bits.
static atomic_int sequence = 2;
static atomic_int epoch = 1;
static atomic_int graph = 1;

static void* publish(void* unused) {
  atomic_fetch_add_explicit(&sequence, 1, memory_order_acq_rel);
#ifndef OMIT_RELEASE
  atomic_thread_fence(memory_order_release);
#endif
  atomic_store_explicit(&epoch, 2, memory_order_relaxed);
  atomic_store_explicit(&graph, 2, memory_order_relaxed);
  atomic_fetch_add_explicit(&sequence, 1, memory_order_release);
  return NULL;
}

int main(void) {
  pthread_t writer;
  pthread_create(&writer, NULL, publish, NULL);
  const int before = atomic_load_explicit(&sequence, memory_order_acquire);
  if (!(before & 1)) {
    const int e = atomic_load_explicit(&epoch, memory_order_relaxed);
    const int g = atomic_load_explicit(&graph, memory_order_relaxed);
    atomic_thread_fence(memory_order_acquire);
    const int after = atomic_load_explicit(&sequence, memory_order_acquire);
    if (before == after) assert(e == g && e == before / 2);
  }
  pthread_join(writer, NULL);
  return 0;
}
