//! Concrete authoring extracted verbatim from the vocabulary layer.
use super::*;
#[cfg(test)]
#[path = "menus/book_tests.rs"]
mod book_tests;

impl MenusRegistrar for PartRegistrar {
    #[cfg(not(target_arch = "wasm32"))]
    fn inventory_slot(
        &mut self,
        id: &str,
        slot: InventorySlotDefinition,
    ) -> Result<(), InventorySlotRefusal> {
        use InventorySlotRefusal as Refusal;
        let result = (|| {
            if self.mod_wasm {
                return Err(Refusal::NotNative);
            }
            if mod_vocab::__private::parts_installation::parts_installed() {
                return Err(Refusal::Frozen);
            }
            let parsed = crate::Identifier::parse_namespaced(id)
                .filter(|_| id.len() <= 256)
                .ok_or(Refusal::BadId)?;
            if !owns_namespace(self.mod_id, parsed.namespace()) {
                return Err(Refusal::NotOwned);
            }
            if self
                .parts
                .inventory_slots
                .iter()
                .any(|other| other.id == id)
            {
                return Err(Refusal::Duplicate);
            }
            if self.parts.inventory_slots.len() >= crate::MAX_INVENTORY_SLOTS {
                return Err(Refusal::TooMany);
            }
            if let Some(sprite) = slot.empty_sprite.as_ref()
                && (sprite.len() > 256 || crate::Identifier::parse_namespaced(sprite).is_none())
            {
                return Err(Refusal::BadSprite);
            }
            self.parts.inventory_slots.push(InventorySlotPart {
                id: id.into(),
                mod_index: self.mod_index,
                definition: slot,
            });
            Ok(())
        })();
        result.inspect_err(|reason| {
            let message = format!("mod {} inventory slot {id:?}: {reason}", self.mod_id);
            self.refused.push(message);
        })
    }

    fn menu_recipe_book(
        &mut self,
        menu: &str,
        book: &crate::RecipeBookTypeKey,
        recipe_type: &str,
        layout: crate::RecipeBookLayout,
        screen: crate::Screen,
    ) -> Result<(), String> {
        let result: Result<(), String> = (|| {
            if mod_vocab::__private::parts_installation::parts_installed() {
                return Err("registry is frozen".into());
            }
            let menu_id =
                crate::Identifier::parse(menu).map_err(|e| format!("invalid menu: {e:?}"))?;
            if !menu.contains(':') || !owns_namespace(self.mod_id, menu_id.namespace()) {
                return Err(
                    "menu namespace must be explicit and owned by the registering mod".into(),
                );
            }
            if !self.recipe_book_types.contains_key(book.as_str()) {
                return Err(format!("unknown recipe book {}", book.as_str()));
            }
            if self.menu_recipe_books.contains_key(menu) {
                return Err("duplicate menu recipe book".into());
            }
            crate::Identifier::parse(recipe_type)
                .map_err(|e| format!("invalid recipe type: {e:?}"))?;
            if !recipe_type.contains(':') {
                return Err("explicit recipe type namespace required".into());
            }
            layout.validate(256)?;
            layout.validate_screen(&screen)?;
            if screen.recipe_book.as_ref() != Some(book) {
                return Err("screen book differs from menu book".into());
            }
            self.menu_recipe_books.insert(
                menu.into(),
                MenuBookDeclaration {
                    owner: self.mod_id,
                    book: book.clone(),
                    recipe_type: recipe_type.into(),
                    layout,
                    screen,
                },
            );
            Ok(())
        })();
        result.map_err(|reason| {
            let message = format!("mod {} menu {menu:?}: {reason}", self.mod_id);
            self.refused.push(message.clone());
            message
        })
    }
    fn menu_screen_extras(&mut self, menu: &str, extras: crate::ScreenExtras) {
        let owned = crate::Identifier::parse(menu)
            .is_ok_and(|id| menu.contains(':') && owns_namespace(self.mod_id, id.namespace()));
        let finite = [extras.armor, extras.offhand]
            .iter()
            .flatten()
            .flatten()
            .all(|at| at.is_finite());
        let problem = if !owned {
            "the menu must be the mod's own, with its namespace"
        } else if !finite {
            "the equipment slots need finite positions"
        } else if self.parts.menu_screen_extras.contains_key(menu) {
            "they are already declared"
        } else {
            (self.parts.menu_screen_extras).insert(menu.into(), (self.mod_index, extras));
            return;
        };
        self.refused.push(format!(
            "mod {} screen extras for menu {menu:?}: {problem}",
            self.mod_id
        ));
    }
    fn attach_menu_part(&mut self, menu: &str, kind: &'static str, part: Arc<dyn MenuPart>) {
        self.attach(|p| &mut p.menus, kind, menu, part);
    }
}
