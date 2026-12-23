# Builds hyprmate.so against the installed Hyprland headers.
CXX      ?= g++
VERSION  := 0.1.0
BUILD    ?= build
PKGS     := hyprland pixman-1 libdrm pangocairo cairo xkbcommon xcb wayland-server
CXXFLAGS ?= -O2 -g
# Hyprland's seat resources are private members; the plugin talks to them directly.
FLAGS    := -std=c++2b -fPIC -fno-gnu-unique -fno-access-control -Wall -Wextra -Wno-unused-parameter -Wno-missing-field-initializers \
            -DWLR_USE_UNSTABLE -DHYPRMATE_VERSION='"$(VERSION)"' $(shell pkg-config --cflags $(PKGS))
LIBS     := $(shell pkg-config --libs pangocairo cairo xkbcommon xcb)

SRC := $(wildcard src/*.cpp)
OBJ := $(SRC:src/%.cpp=$(BUILD)/%.o)

all: $(BUILD)/hyprmate.so

$(BUILD)/hyprmate.so: $(OBJ)
	$(CXX) $(CXXFLAGS) $(LDFLAGS) -shared -o $@ $^ $(LIBS)

$(BUILD)/%.o: src/%.cpp | $(BUILD)
	$(CXX) $(CXXFLAGS) $(FLAGS) -MD -MP -c -o $@ $<

$(BUILD):
	mkdir -p $@

clean:
	rm -rf $(BUILD)

.PHONY: all clean
-include $(OBJ:.o=.d)
