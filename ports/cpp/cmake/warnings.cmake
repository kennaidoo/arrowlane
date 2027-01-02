add_library(al_warnings INTERFACE)
target_compile_options(al_warnings INTERFACE
  $<$<COMPILE_LANGUAGE:CXX>:-Wall -Wextra -Wpedantic -Werror>)
