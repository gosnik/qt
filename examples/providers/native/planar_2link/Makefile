CC ?= cc
CFLAGS ?= -std=c11 -Wall -Wextra -Werror -I../../../../sdk/native
LIB = libplanar_2link.so

all: $(LIB)

$(LIB): planar_2link.c ../../../../sdk/native/qt_native_provider.h
	$(CC) $(CFLAGS) -fPIC -shared planar_2link.c -lm -o $@

test: test_planar_2link.c planar_2link.c ../../../../sdk/native/qt_native_provider.h
	$(CC) $(CFLAGS) test_planar_2link.c planar_2link.c -lm -o planar_2link_test
	./planar_2link_test

invalid: planar_2link.c ../../../../sdk/native/qt_native_provider.h
	$(CC) $(CFLAGS) -DQT_PROVIDER_INVALID_ABI -fPIC -shared planar_2link.c -lm -o libplanar_2link_invalid.so

clean:
	rm -f $(LIB) libplanar_2link_invalid.so planar_2link_test
