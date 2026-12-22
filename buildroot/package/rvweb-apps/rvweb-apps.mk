################################################################################
#
# rvweb-apps
#
################################################################################

RVWEB_APPS_VERSION = 1
RVWEB_APPS_SITE = $(BR2_EXTERNAL_RVWEB_PATH)/package/rvweb-apps/src
RVWEB_APPS_SITE_METHOD = local
# host-fontconfig: fc-cache for board/post-build-desktop.sh
RVWEB_APPS_DEPENDENCIES = fltk host-fontconfig

define RVWEB_APPS_BUILD_CMDS
	$(TARGET_CXX) $(TARGET_CXXFLAGS) -std=c++17 -Wall -o $(@D)/rvweb-apps \
		$(@D)/main.cpp $(@D)/desk.cpp $(@D)/files.cpp $(@D)/edit.cpp \
		$(TARGET_LDFLAGS) -lfltk -lX11
	$(TARGET_CC) $(TARGET_CFLAGS) -Wall -o $(@D)/xkbcache $(@D)/xkbcache.c $(TARGET_LDFLAGS)
endef

define RVWEB_APPS_INSTALL_TARGET_CMDS
	$(INSTALL) -D -m 0755 $(@D)/rvweb-apps $(TARGET_DIR)/usr/bin/rvweb-apps
	ln -sf rvweb-apps $(TARGET_DIR)/usr/bin/rvdesk
	ln -sf rvweb-apps $(TARGET_DIR)/usr/bin/rvfiles
	ln -sf rvweb-apps $(TARGET_DIR)/usr/bin/rvedit
	$(INSTALL) -D -m 0755 $(@D)/xkbcache $(TARGET_DIR)/usr/share/rvweb/xkb/xkbcache
endef

$(eval $(generic-package))
